#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_db::Migration;
use forge_db::digest_of;
use forge_db::open_database;
use forge_task::migrations::task_migrations;

pub(crate) const PROJECT_KEY: &str = "test-project";

pub(crate) struct FixedClock(pub(crate) DateTime<Utc>);

impl forge_infra::ports::Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

pub(crate) const FIXED_NOW: &str = "2026-06-01T08:30:00.000Z";

#[cfg(test)]
pub(crate) fn fixed_clock() -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(FIXED_NOW)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

#[cfg(test)]
pub(crate) fn reopen(file: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(file).expect("reopen db")
}

#[cfg(test)]
pub(crate) fn open_task_db(file: &Path) -> rusqlite::Connection {
    open_database(
        file,
        forge_task::migrations::TASK_DOMAIN,
        &task_migrations(),
        "2026-01-01",
    )
    .expect("open task db")
}

/// 只应用到 `max_version` 及之前的迁移（备份/拒开语义切片用）。
#[cfg(test)]
pub(crate) fn open_task_db_upto(file: &Path, max_version: u32) -> rusqlite::Connection {
    let migrations: Vec<Migration> = task_migrations()
        .into_iter()
        .filter(|m| m.version <= max_version)
        .collect();
    open_database(
        file,
        forge_task::migrations::TASK_DOMAIN,
        &migrations,
        "2026-01-01",
    )
    .expect("open task db up to version")
}

/// 目录下迁移备份与临时残留文件名清单（`.bak-` 或 `.tmp` 结尾旁证）。
#[cfg(test)]
pub(crate) fn backup_file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| {
            let path = Path::new(name);
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                || name.contains(".bak-")
        })
        .collect();
    names.sort();
    names
}

/// 经 add_tasks 公开写径种一张切片任务（依赖边同径写入）。
#[cfg(test)]
pub(crate) fn add_fixture_task(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    depends_on: &[&str],
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &forge_task::add::AddTaskInput {
            project_key: "test-project",
            slug,
            title: "切片任务",
            brief: Some("切片简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on,
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

#[cfg(test)]
pub(crate) fn status_of(conn: &rusqlite::Connection, task_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("seeded task row")
}

#[cfg(test)]
pub(crate) fn brief_of(conn: &rusqlite::Connection, task_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT brief FROM task_tasks WHERE id = ?1",
        rusqlite::params![task_id],
        |row| row.get(0),
    )
    .expect("seeded task row")
}

#[cfg(test)]
pub(crate) fn task_count(conn: &rusqlite::Connection) -> usize {
    conn.query_row("SELECT COUNT(*) FROM task_tasks", [], |row| {
        row.get::<_, i64>(0)
    })
    .map(|count| usize::try_from(count).expect("non-negative task count"))
    .expect("count tasks")
}

#[cfg(test)]
pub(crate) fn task_record_verbs(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Vec<(String, String)> {
    let mut statement = conn
        .prepare("SELECT verb, actor FROM task_records WHERE task_id = ?1 ORDER BY created_at, id")
        .expect("prepare records");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("query records");
    rows.collect::<Result<Vec<_>, _>>().expect("record rows")
}

/// 建卡写径自带的 add 审计行之外的增量记录行（按记录 id 差集）。
#[cfg(test)]
pub(crate) fn appended_records<'a>(
    before: &[forge_task::audit::AuditRecord],
    after: &'a [forge_task::audit::AuditRecord],
) -> Vec<&'a forge_task::audit::AuditRecord> {
    let known: std::collections::HashSet<&str> = before.iter().map(|r| r.id.as_str()).collect();
    after
        .iter()
        .filter(|record| !known.contains(record.id.as_str()))
        .collect()
}

#[cfg(test)]
pub(crate) fn record_count(conn: &rusqlite::Connection, task_id: &str) -> usize {
    conn.query_row(
        "SELECT COUNT(*) FROM task_records WHERE task_id = ?1",
        rusqlite::params![task_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| usize::try_from(count).expect("non-negative record count"))
    .expect("count records")
}

pub(crate) const DIGEST_V1: &str =
    "f94ba6da511fbd8ef8a44567dbacf545d4569dc0438b89ca3e28a8a5450d840c";
pub(crate) const DIGEST_V2: &str =
    "d3cffebe9436c53d58292cef6ff8bff83c9ceeec00e900a072df2c32a0b605f2";
pub(crate) const DIGEST_V3: &str =
    "ff6bc870f2fa3cd58d874d657b721d4a717405751d97723110ec9ddc4de12b3f";
pub(crate) const DIGEST_V4: &str =
    "68c7fd66d108583d096b8041bde7c3ca7a8cc6bb9cab409c152f72e089a04c6f";

pub(crate) const SIX_TABLES: [&str; 6] = [
    "task_tasks",
    "task_edges",
    "task_records",
    "task_settlements",
    "task_checkpoints",
    "task_session_links",
];

pub(crate) const APPEND_ONLY_TRIGGERS: [&str; 6] = [
    "trg_task_settlements_no_update",
    "trg_task_settlements_no_delete",
    "trg_task_checkpoints_no_update",
    "trg_task_checkpoints_no_delete",
    "trg_task_records_no_update",
    "trg_task_records_no_delete",
];

/// 真实共库含会话内容，样本不入 git：测试内按 dsh 迁移链现建，其它域只落版本与指纹行（结构事实，无内容）。
#[cfg(test)]
pub(crate) fn build_shared_sample_db(file: &Path) -> rusqlite::Connection {
    let conn = open_database(file, TASK_DOMAIN, &task_migrations(), "2026-01-01")
        .expect("build task-loop domain by dsh migration chain");
    for (domain, version) in OTHER_DOMAIN_VERSIONS {
        conn.execute(
            "INSERT INTO schema_meta (domain, version, applied_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![domain, version, FIXED_NOW],
        )
        .expect("seed other-domain version row");
    }
    for (domain, version, digest) in OTHER_DOMAIN_DIGESTS {
        conn.execute(
            "INSERT INTO migration_digests (domain, version, digest) VALUES (?1, ?2, ?3)",
            rusqlite::params![domain, version, digest],
        )
        .expect("seed other-domain digest row");
    }
    conn
}

#[cfg(test)]
pub(crate) fn schema_snapshot(
    conn: &rusqlite::Connection,
) -> Vec<(String, String, String, String)> {
    let mut statement = conn
        .prepare(
            "SELECT type, name, tbl_name, ifnull(sql, '') FROM sqlite_master
             WHERE name NOT LIKE 'sqlite_%'
             ORDER BY type, name",
        )
        .expect("prepare schema snapshot");
    let rows = statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("query schema snapshot");
    rows.collect::<Result<Vec<_>, _>>().expect("schema rows")
}

#[cfg(test)]
pub(crate) fn version_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<i64> {
    let mut statement = conn
        .prepare("SELECT version FROM schema_meta WHERE domain = ?1 ORDER BY version")
        .expect("prepare version rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| row.get(0))
        .expect("query version rows");
    rows.collect::<Result<Vec<_>, _>>().expect("version rows")
}

#[cfg(test)]
pub(crate) fn digest_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<(i64, String)> {
    let mut statement = conn
        .prepare("SELECT version, digest FROM migration_digests WHERE domain = ?1 ORDER BY version")
        .expect("prepare digest rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("query digest rows");
    rows.collect::<Result<Vec<_>, _>>().expect("digest rows")
}

pub(crate) const TASK_DOMAIN: &str = forge_task::migrations::TASK_DOMAIN;

pub(crate) const OTHER_DOMAINS: [&str; 3] = ["knowledge", "project", "spec"];

pub(crate) const OTHER_DOMAIN_VERSIONS: [(&str, i64); 12] = [
    ("knowledge", 1),
    ("knowledge", 2),
    ("knowledge", 3),
    ("knowledge", 4),
    ("knowledge", 5),
    ("knowledge", 6),
    ("knowledge", 7),
    ("project", 1),
    ("project", 2),
    ("spec", 1),
    ("spec", 2),
    ("spec", 3),
];

pub(crate) const OTHER_DOMAIN_DIGESTS: [(&str, i64, &str); 12] = [
    (
        "knowledge",
        1,
        "eb53847a54373febb09f7f4ca49de8b2aaac88d9174d49ec61a593ef19121cf9",
    ),
    (
        "knowledge",
        2,
        "adbab473f3ddf84f123cd6aab2abe7f21bfaf5b02b8fad8dffb8b05de11058ce",
    ),
    (
        "knowledge",
        3,
        "b12612cf551adea32acd31bab8fc12cf4d29a00307892af2657d2f946c032d48",
    ),
    (
        "knowledge",
        4,
        "f24ef32afa4b37f894354790da715eef02959eb0c8e561108dffaeec440abca2",
    ),
    (
        "knowledge",
        5,
        "950d5b438657764dd98741136ff8907092ca472b6346dedb477dbbf01e58089b",
    ),
    (
        "knowledge",
        6,
        "666622ad27484cb5f7b458424f99febe90cfd61a29f6a2e4b7208765158d7aa6",
    ),
    (
        "knowledge",
        7,
        "ac2512bc405153322dce0c879e9c8f1f79e5e356436242514cd570cbf36b7337",
    ),
    (
        "project",
        1,
        "12c2716a2f9f45efbefdc867206277351e0353324dc571afca990785762b6d6d",
    ),
    (
        "project",
        2,
        "e59bb774c1494976ed23f31cdbecdfcf08b5f7322eab2dbb5db605e001a90972",
    ),
    (
        "spec",
        1,
        "ef036e910dbb5c21a345aee7507a50efab7e2ebf64bf641c97b072a6415080bd",
    ),
    (
        "spec",
        2,
        "5eb65e675b0946aaad710fd2d8d03e2d37aa23e24085e4bbd2d3c61b2d056eae",
    ),
    (
        "spec",
        3,
        "a1726f335714525c691f4f2951e74c98d018db09623c35f4004471458dc7f272",
    ),
];

pub(crate) type DomainLedgerRows<'a> = Vec<(&'a str, Vec<i64>, Vec<(i64, String)>)>;

/// 经 checkpoints 公开写径登记一张检查点。
#[cfg(test)]
pub(crate) fn append_fixture_checkpoint(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    project_key: &str,
    slug: &str,
    mark: forge_task::checkpoints::CheckpointMark,
) {
    forge_task::checkpoints::append_checkpoint(
        conn,
        clock,
        &forge_task::checkpoints::AppendCheckpointInput {
            project_key,
            slug,
            mark,
            wave_seq: None,
            base_commit_hash: "abc1234",
            snapshots: forge_task::checkpoints::CheckpointSnapshots {
                tasks_total: 0,
                commits_total: 0,
                fixes_total: 0,
                evidence_debts_total: 0,
            },
        },
    )
    .expect("append fixture checkpoint");
}

/// 跨容器时序读全量检查点（测试断言行数与行序用）。
#[cfg(test)]
pub(crate) fn checkpoint_rows(
    conn: &rusqlite::Connection,
) -> Vec<forge_task::checkpoints::Checkpoint> {
    use forge_task::checkpoints::{Checkpoint, CheckpointMark, CheckpointSnapshots};

    let mut statement = conn
        .prepare(
            "SELECT id, project_key, slug, mark, wave_seq, created_at, base_commit_hash, \
             tasks_total, commits_total, fixes_total, evidence_debts_total \
             FROM task_checkpoints ORDER BY created_at, id",
        )
        .expect("prepare checkpoints");
    let rows = statement
        .query_map([], |row| {
            let mark: String = row.get(3)?;
            Ok(Checkpoint {
                id: row.get(0)?,
                project_key: row.get(1)?,
                slug: row.get(2)?,
                mark: CheckpointMark::parse(&mark).expect("checkpoint mark in vocabulary"),
                wave_seq: row
                    .get::<_, Option<i64>>(4)?
                    .map(|v| u32::try_from(v).expect("wave_seq fits u32")),
                created_at: row.get(5)?,
                base_commit_hash: row.get(6)?,
                snapshots: CheckpointSnapshots {
                    tasks_total: row.get::<_, i64>(7)?.max(0).cast_unsigned(),
                    commits_total: row.get::<_, i64>(8)?.max(0).cast_unsigned(),
                    fixes_total: row.get::<_, i64>(9)?.max(0).cast_unsigned(),
                    evidence_debts_total: row.get::<_, i64>(10)?.max(0).cast_unsigned(),
                },
            })
        })
        .expect("query checkpoints");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("checkpoint rows")
}

pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}

/// 经 add_tasks 公开写径种一张带验收判据的任务。
#[cfg(test)]
pub(crate) fn add_task_with_ac(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    ac: &[&str],
) -> forge_task::add::AddTaskResult {
    let ac_json = serde_json::to_string(ac).expect("serialize ac");
    forge_task::add::add_task(
        conn,
        clock,
        &forge_task::add::AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "复核切片任务",
            brief: Some("复核切片简报"),
            acceptance_criteria_json: Some(&ac_json),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task with ac")
}

#[cfg(test)]
pub(crate) fn claim_fixture(
    conn: &mut rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    local_id: &str,
) {
    forge_task::claim::claim(
        conn,
        clock,
        &forge_task::claim::ClaimInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: Some(local_id),
            session_id: "dispatch-session",
            predicate: None,
        },
    )
    .expect("claim fixture task");
}

#[cfg(test)]
pub(crate) fn ac_all_met_json(ac: &[&str]) -> String {
    serde_json::Value::Array(
        ac.iter()
            .map(|criterion| {
                serde_json::json!({ "criterion": criterion, "met": true, "evidence": "ok" })
            })
            .collect(),
    )
    .to_string()
}

#[cfg(test)]
pub(crate) fn submit_fixture_success(
    conn: &mut rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    local_id: &str,
    ac: &[&str],
) {
    let ac_json = ac_all_met_json(ac);
    forge_task::submit::submit(
        conn,
        clock,
        &forge_task::submit::SubmitInput {
            project_key: PROJECT_KEY,
            slug,
            local_id,
            result: forge_task::submit::SubmitResult::Success,
            summary: Some("夹具成功结算"),
            blocked: None,
            ac_results_json: Some(&ac_json),
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: None,
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("submit fixture success");
}

#[cfg(test)]
pub(crate) fn submit_fixture_blocked(
    conn: &mut rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    local_id: &str,
    reason: &str,
    ac_results_json: Option<&str>,
) {
    forge_task::submit::submit(
        conn,
        clock,
        &forge_task::submit::SubmitInput {
            project_key: PROJECT_KEY,
            slug,
            local_id,
            result: forge_task::submit::SubmitResult::Blocked,
            summary: None,
            blocked: Some(forge_task::submit::BlockedInfo {
                reason,
                kind: None,
                recurrence_of: None,
            }),
            ac_results_json,
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: None,
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("submit fixture blocked");
}

/// 按任务链读全量结算行（排序锚同 SettlementRepo：created_at, seq, id）。
#[cfg(test)]
pub(crate) fn settlement_rows(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Vec<forge_task::repos::SettlementRow> {
    let mut statement = conn
        .prepare(
            "SELECT id, task_id, seq, fix_root_id, result, ac_results_json, commit_hash, \
             evidence_json, created_at FROM task_settlements WHERE task_id = ?1 \
             ORDER BY created_at, seq, id",
        )
        .expect("prepare settlements");
    let rows = statement
        .query_map(rusqlite::params![task_id], |row| {
            Ok(forge_task::repos::SettlementRow {
                id: row.get(0)?,
                task_id: row.get(1)?,
                seq: row.get(2)?,
                fix_root_id: row.get(3)?,
                result: row.get(4)?,
                ac_results_json: row.get(5)?,
                commit_hash: row.get(6)?,
                evidence_json: row.get(7)?,
                created_at: row.get(8)?,
            })
        })
        .expect("query settlements");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("settlement rows")
}

/// 容器内 `fix-<n>` 形局部键清单。
#[cfg(test)]
pub(crate) fn fix_local_ids(conn: &rusqlite::Connection, slug: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT local_id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 \
             AND local_id LIKE 'fix-%' ORDER BY local_id",
        )
        .expect("prepare fix ids");
    let rows = statement
        .query_map(rusqlite::params![PROJECT_KEY, slug], |row| row.get(0))
        .expect("query fix ids");
    rows.collect::<Result<Vec<_>, _>>().expect("fix local ids")
}
