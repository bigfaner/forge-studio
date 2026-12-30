//! 目标 2 地基切片：`dispatch_events` 单表迁移、约束、只追加触发器、dsh 域隔离、
//! 三条单流热路径索引命中与词表封闭性。库一律真实临时文件库。

mod support;

use std::sync::Arc;

use forge_db::digest_of;
use forge_dispatch::errors::DispatchError;
use forge_dispatch::events::{
    DispatchAppend, EventLog, EventType, ProgressScenario, SQL_LATEST_BY_ENTITY,
    SQL_LIST_BY_ENTITY, SQL_LIST_BY_SCOPE, SQL_LIST_BY_SESSION, Stream,
};
use forge_dispatch::migrations::{STUDIO_DOMAIN, STUDIO_VERSION_CEILING};
use rusqlite::params;
use support::{
    FixedClock, KERNEL_TASK_VERBS, PROJECT_KEY, fixed_clock, i64_rows, open_dispatch_db,
    open_forge_db, scalar_i64, string_rows,
};

#[cfg(test)]
fn event(
    slug: Option<&str>,
    event_type: EventType,
    entity_id: Option<&str>,
    session_id: Option<&str>,
) -> DispatchAppend {
    DispatchAppend {
        project_key: PROJECT_KEY.to_owned(),
        slug: slug.map(str::to_owned),
        event_type,
        entity_id: entity_id.map(str::to_owned),
        session_id: session_id.map(str::to_owned),
        payload: serde_json::json!({ "local_id": "01" }),
    }
}

#[cfg(test)]
fn append(
    log: &EventLog<'_>,
    slug: Option<&str>,
    event_type: EventType,
    entity_id: Option<&str>,
    session_id: Option<&str>,
) -> forge_dispatch::events::DispatchEvent {
    log.append(&event(slug, event_type, entity_id, session_id))
        .expect("append event")
}

#[test]
fn migration_creates_single_table_with_indexes_and_triggers() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));

    let tables = string_rows(
        &conn,
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    );
    assert_eq!(
        tables,
        ["dispatch_events", "migration_digests", "schema_meta"],
        "forge-studio 域只新增 dispatch_events 一张业务表（另两张为 forge-db 机制表）"
    );

    let indexes = string_rows(
        &conn,
        "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'dispatch_events' ORDER BY name",
    );
    assert_eq!(
        indexes,
        [
            "idx_dispatch_events_attempt_claimed",
            "idx_dispatch_events_entity",
            "idx_dispatch_events_scope",
            "idx_dispatch_events_session",
            "idx_dispatch_events_timeline",
            "sqlite_autoindex_dispatch_events_1",
        ],
        "5 个复合索引 + id UNIQUE 的隐式自动索引"
    );

    let triggers = string_rows(
        &conn,
        "SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'dispatch_events' ORDER BY name",
    );
    assert_eq!(
        triggers,
        [
            "trg_dispatch_events_no_delete",
            "trg_dispatch_events_no_update",
        ]
    );

    assert_eq!(STUDIO_VERSION_CEILING, 3);
    let v3 = forge_dispatch::migrations::dispatch_migrations()
        .into_iter()
        .find(|m| m.version == 3)
        .expect("v3 迁移应存在");
    assert_eq!(
        digest_of(&v3.statements),
        forge_dispatch::migrations::STUDIO_V3_DIGEST,
        "v3 语句须与真实共库指纹逐字一致"
    );
    let versions = i64_rows(
        &conn,
        &format!(
            "SELECT version FROM schema_meta WHERE domain = '{STUDIO_DOMAIN}' ORDER BY version"
        ),
    );
    assert_eq!(
        versions,
        [1, 2, i64::from(STUDIO_VERSION_CEILING)],
        "studio 域版本链 v1→v3"
    );
}

#[test]
fn ck_dispatch_events_slug_rejects_invalid_shapes() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));

    let insert = |id: &str, slug: Option<&str>, stream: &str| {
        conn.execute(
            "INSERT INTO dispatch_events (id, project_key, slug, stream, event_type, \
             payload_json, created_at) VALUES (?1, 'p', ?2, ?3, 'run.opened', '{}', 't')",
            params![id, slug, stream],
        )
    };
    let schedule_with_slug = insert("bad-1", Some("a"), "schedule");
    let run_without_slug = insert("bad-2", None::<&str>, "run");
    let schedule_err = schedule_with_slug
        .expect_err("schedule 流 slug 必为 NULL")
        .to_string();
    let run_err = run_without_slug
        .expect_err("其余五流 slug 必为非空串")
        .to_string();
    assert!(
        schedule_err.contains("ck_dispatch_events_slug"),
        "失败须来自 slug 约束本身：{schedule_err}"
    );
    assert!(
        run_err.contains("ck_dispatch_events_slug"),
        "失败须来自 slug 约束本身：{run_err}"
    );

    assert_eq!(
        insert("ok-1", None::<&str>, "schedule").expect("合法 schedule 行可写入"),
        1
    );
    assert_eq!(
        insert("ok-2", Some("a"), "run").expect("合法 run 行可写入"),
        1
    );
}

#[test]
fn update_and_delete_are_rejected_by_append_only_triggers() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = EventLog::new(&conn, &clock);
    append(
        &log,
        Some("a"),
        EventType::RunOpened,
        Some("run-1"),
        Some("s1"),
    );

    let update = conn.execute("UPDATE dispatch_events SET payload_json = '{}'", []);
    let delete = conn.execute("DELETE FROM dispatch_events", []);
    assert!(
        update
            .unwrap_err()
            .to_string()
            .contains("append-only violation (update)"),
        "UPDATE 必被触发器拒绝"
    );
    assert!(
        delete
            .unwrap_err()
            .to_string()
            .contains("append-only violation (delete)"),
        "DELETE 必被触发器拒绝"
    );
    assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM dispatch_events"), 1);
}

#[test]
fn append_roundtrip_and_three_single_stream_queries() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = EventLog::new(&conn, &clock);

    let first = append(
        &log,
        Some("a"),
        EventType::RunOpened,
        Some("run-1"),
        Some("s1"),
    );
    let second = append(
        &log,
        Some("a"),
        EventType::AttemptClaimed,
        Some("attempt-1"),
        Some("s1"),
    );
    let third = append(
        &log,
        Some("b"),
        EventType::AttemptClaimed,
        Some("attempt-2"),
        Some("s2"),
    );
    let fourth = append(
        &log,
        None,
        EventType::ScheduleCreated,
        Some("chain-1"),
        None,
    );

    assert!(
        first.seq < second.seq && second.seq < third.seq && third.seq < fourth.seq,
        "seq 全局单调，固定时钟同时间戳下仍确定排序"
    );
    assert_eq!(first.created_at, support::FIXED_NOW);
    assert_ne!(first.id, second.id);
    assert_eq!(first.payload_json, r#"{"local_id":"01"}"#);
    assert_eq!(first.event_type, EventType::RunOpened);
    assert_eq!(first.stream, Stream::Run);

    let by_session = log
        .list_by_session("s1", Stream::Attempt)
        .expect("session query");
    assert_eq!(
        by_session.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [second.seq],
        "会话反查只取本会话本流，按 seq 升序"
    );

    let by_scope_a = log
        .list_by_scope(PROJECT_KEY, Stream::Attempt, Some("a"))
        .expect("scope query");
    assert_eq!(
        by_scope_a.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [second.seq]
    );
    let schedule_stream = log
        .list_by_scope(PROJECT_KEY, Stream::Schedule, None)
        .expect("schedule scope query");
    assert_eq!(
        schedule_stream
            .iter()
            .map(|e| e.event_type)
            .collect::<Vec<_>>(),
        [EventType::ScheduleCreated],
        "schedule 流以 slug IS NULL 折叠"
    );

    let by_entity = log
        .list_by_entity(PROJECT_KEY, Stream::Attempt, "attempt-1")
        .expect("entity query");
    assert_eq!(by_entity.len(), 1);
    assert_eq!(by_entity[0].id, second.id);
}

#[test]
fn slug_constraint_fails_closed_before_transaction() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = EventLog::new(&conn, &clock);

    let schedule_with_slug = log.append(&event(Some("a"), EventType::ScheduleCreated, None, None));
    let run_without_slug = log.append(&event(None, EventType::RunOpened, None, Some("s1")));
    assert!(matches!(
        schedule_with_slug,
        Err(DispatchError::SlugConstraint(Stream::Schedule))
    ));
    assert!(matches!(
        run_without_slug,
        Err(DispatchError::SlugConstraint(Stream::Run))
    ));
    assert_eq!(scalar_i64(&conn, "SELECT COUNT(*) FROM dispatch_events"), 0);
}

#[test]
fn closed_event_type_vocabulary_roundtrips() {
    let all: [EventType; 26] = [
        EventType::RunOpened,
        EventType::RunDriverAttached,
        EventType::RunDriverDetached,
        EventType::RunEnded,
        EventType::RunNonProgressStop,
        EventType::RunFlywheelRecorded,
        EventType::AttemptClaimed,
        EventType::AttemptExpectedType,
        EventType::AttemptWorkerStarted,
        EventType::AttemptAgentTypeMismatch,
        EventType::AttemptSubmitReminded,
        EventType::AttemptWorkerStopped,
        EventType::AttemptSettled,
        EventType::AttemptStalled,
        EventType::AttemptReleased,
        EventType::TriageRequested,
        EventType::TriageAnalystDispatched,
        EventType::TriageSubmitted,
        EventType::TriageCacheReplayed,
        EventType::ScheduleCreated,
        EventType::ScheduleUpdated,
        EventType::ScheduleNodeDone,
        EventType::ScheduleStopped,
        EventType::Progress(ProgressScenario::PoolPending),
        EventType::EscalationOpened,
        EventType::EscalationResolved,
    ];
    for event_type in all {
        assert_eq!(
            EventType::parse(event_type.as_str()),
            Some(event_type),
            "词表必须可往返：{event_type:?}"
        );
    }
    assert_eq!(EventType::parse("run.unknown"), None);
    assert_eq!(
        EventType::parse("blocked/with-fix"),
        Some(EventType::Progress(ProgressScenario::BlockedWithFix))
    );
    assert_eq!(ProgressScenario::parse("startup/from-scratch"), None);
}

#[test]
fn hot_path_queries_hit_composite_indexes_without_full_scan() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = EventLog::new(&conn, &clock);
    append(
        &log,
        Some("a"),
        EventType::RunOpened,
        Some("run-1"),
        Some("s1"),
    );
    append(
        &log,
        Some("a"),
        EventType::AttemptClaimed,
        Some("attempt-1"),
        Some("s1"),
    );
    append(
        &log,
        None,
        EventType::ScheduleCreated,
        Some("chain-1"),
        None,
    );

    let cases = [
        (
            SQL_LIST_BY_SESSION,
            params!["s1", "attempt"],
            "idx_dispatch_events_session",
        ),
        (
            SQL_LIST_BY_SCOPE,
            params![PROJECT_KEY, "run", Some("a")],
            "idx_dispatch_events_scope",
        ),
        (
            SQL_LIST_BY_ENTITY,
            params![PROJECT_KEY, "attempt", "attempt-1"],
            "idx_dispatch_events_entity",
        ),
        (
            SQL_LATEST_BY_ENTITY,
            params![PROJECT_KEY, "escalated:task-1"],
            "idx_dispatch_events_entity",
        ),
    ];
    for (sql, bind, index) in cases {
        let mut statement = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("prepare explain");
        let details: Vec<String> = statement
            .query_map(bind, |row| row.get::<_, String>(3))
            .expect("run explain")
            .collect::<Result<Vec<_>, _>>()
            .expect("explain rows");
        let joined = details.join("\n");
        assert!(
            joined.contains(index),
            "热路径必须命中 {index}，计划：{joined}"
        );
        assert!(
            !joined.contains("SCAN dispatch_events"),
            "热路径禁止全表扫描，计划：{joined}"
        );
    }
}

#[test]
fn dsh_domain_version_rows_unchanged_and_no_non_kernel_verbs() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let conn = shared.lock().expect("lock conn");

    let domains = string_rows(
        &conn,
        "SELECT DISTINCT domain FROM schema_meta ORDER BY domain",
    );
    assert_eq!(
        domains,
        ["forge-studio", "spec", "task-loop"],
        "开库只落本工作区三域版本行，不触碰 dsh knowledge/project 域"
    );
    let spec_versions = i64_rows(
        &conn,
        "SELECT version FROM schema_meta WHERE domain = 'spec' ORDER BY version",
    );
    let task_versions = i64_rows(
        &conn,
        "SELECT version FROM schema_meta WHERE domain = 'task-loop' ORDER BY version",
    );
    assert_eq!(spec_versions, [1, 2, 3], "spec 域版本行保持原状");
    assert_eq!(task_versions, [1, 2, 3, 4], "task-loop 域版本行保持原状");
    let digest_rows = scalar_i64(
        &conn,
        "SELECT COUNT(*) FROM migration_digests WHERE domain = 'forge-studio'",
    );
    assert_eq!(digest_rows, 3, "forge-studio 域 v1–v3 各一行指纹");

    let dispatch_migrations = forge_dispatch::migrations::dispatch_migrations();
    assert_eq!(
        digest_of(&dispatch_migrations[0].statements).len(),
        64,
        "v1 指纹可计算"
    );

    let clock = fixed_clock();
    let log = EventLog::new(&conn, &clock);
    append(
        &log,
        Some("a"),
        EventType::RunOpened,
        Some("run-1"),
        Some("s1"),
    );
    append(
        &log,
        Some("a"),
        EventType::AttemptClaimed,
        Some("attempt-1"),
        Some("s1"),
    );
    append(
        &log,
        None,
        EventType::ScheduleCreated,
        Some("chain-1"),
        None,
    );

    assert_eq!(
        scalar_i64(&conn, "SELECT COUNT(*) FROM task_records"),
        0,
        "调度域不向内核 task_records 写任何行"
    );
    let verbs = string_rows(&conn, "SELECT DISTINCT verb FROM task_records");
    assert!(
        verbs
            .iter()
            .all(|verb| KERNEL_TASK_VERBS.contains(&verb.as_str())),
        "task_records 动词面不含非内核 verb"
    );
}

#[test]
fn dispatch_service_skeleton_routes_through_injected_clock() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = forge_db::open_shared(
        &root.path().join("dispatch.db"),
        &[(
            STUDIO_DOMAIN,
            forge_dispatch::migrations::dispatch_migrations().as_slice(),
        )],
        "2026-01-01",
    )
    .expect("open shared dispatch db");
    let clock: FixedClock = fixed_clock();
    let service = forge_dispatch::DispatchService::new(Arc::clone(&shared), Arc::new(clock));

    let appended = service
        .with_event_log(|conn, clock| {
            let log = EventLog::new(conn, clock);
            log.append(&event(
                Some("a"),
                EventType::RunOpened,
                Some("run-1"),
                Some("s1"),
            ))
        })
        .expect("append via service");
    assert_eq!(appended.created_at, support::FIXED_NOW);

    let listed = service
        .with_event_log(|conn, clock| {
            let log = EventLog::new(conn, clock);
            log.list_by_scope(PROJECT_KEY, Stream::Run, Some("a"))
        })
        .expect("query via service");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, appended.id);
}
