//! 规格流转契约测试：按参照 `plugins/spec/host/domain/specs/service.ts` 的
//! `transitionByKey` 与 `goal-advance.ts` 批准边沿链写转写（dsh-forge@91a4736d）。
//! 边表校验、两写同事务、必填理由门、废弃摘链、批准连跳逐场景；每条隐含联动
//! 场景经另一连接回读，确认只可见提交后的终态快照、看不到任何中间态。

use forge_db::open_database;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::errors::SpecError;
use forge_spec::machines::SpecStatus;
use forge_spec::repos::Repos;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, SpecService, TransitionActor, TransitionSpecInput,
};

const KEY: &str = "Z-project-demo@deadbeef";
const NOW: chrono::DateTime<chrono::Utc> = match chrono::DateTime::from_timestamp(1_768_000_000, 0)
{
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

fn ts_at(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    NOW + chrono::Duration::seconds(seconds)
}

/// 测试骨架：临时文件库（v1→v3 全迁移）+ 落盘真实写缝。
struct Harness {
    dir: tempfile::TempDir,
    writer: FsDocWriter,
    conn: rusqlite::Connection,
}

#[cfg(test)]
impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let writer = FsDocWriter {
            project_root: dir.path().to_path_buf(),
        };
        let file = dir.path().join("spec.db");
        let conn = open_database(
            &file,
            forge_spec::migrations::SPEC_DOMAIN,
            &forge_spec::migrations::spec_migrations(),
            "2026-01-01",
        )
        .expect("open db");
        Self { dir, writer, conn }
    }

    fn service(&self) -> SpecService<'_> {
        SpecService::new(&self.conn, &self.writer)
    }

    fn second_connection(&self) -> rusqlite::Connection {
        let file = self.dir.path().join("spec.db");
        forge_db::open_readonly(&file).expect("open readonly")
    }

    /// 第二条可写连接（并发竞窗场景的「外部写方」）。
    fn second_writable_connection(&self) -> rusqlite::Connection {
        let file = self.dir.path().join("spec.db");
        open_database(
            &file,
            forge_spec::migrations::SPEC_DOMAIN,
            &forge_spec::migrations::spec_migrations(),
            "2026-01-01",
        )
        .expect("open writable db")
    }

    fn valid_input() -> CreateSpecInput {
        CreateSpecInput {
            project_key: KEY.to_owned(),
            slug: "demo-spec".to_owned(),
            title: "演示规格".to_owned(),
            tiers: Some(vec!["internal-api".to_owned()]),
            goals: vec![
                GoalInput {
                    title: "目标一".to_owned(),
                    brief: None,
                    acs: vec!["判据 A".to_owned()],
                },
                GoalInput {
                    title: "目标二".to_owned(),
                    brief: None,
                    acs: vec!["判据 B".to_owned()],
                },
            ],
            doc_rel_path: None,
            doc_content: None,
            milestone_id: None,
        }
    }

    fn seed(&self) -> forge_spec::repos::SpecRow {
        self.service()
            .create_spec(&Self::valid_input(), NOW)
            .expect("seed create")
    }

    fn seed_milestone(&self, milestone_id: &str) {
        let repos = Repos::new(&self.conn);
        repos
            .roadmaps
            .insert_seed(
                "rm-1",
                KEY,
                "demo-roadmap",
                "路线图",
                "2026-11-18T00:00:00.000Z",
            )
            .expect("seed roadmap");
        repos
            .milestones
            .insert_seed(
                milestone_id,
                "rm-1",
                1,
                "里程碑一",
                "2026-11-18T00:00:00.000Z",
            )
            .expect("seed milestone");
    }

    fn transition(&self, slug: &str, to: SpecStatus, seconds: i64, note: Option<&str>) {
        self.service()
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: slug.to_owned(),
                    to,
                    note: note.map(str::to_owned),
                    actor: TransitionActor::Ui,
                },
                ts_at(seconds),
            )
            .expect("transition");
    }

    /// 目标终审状态种子（正式写径属 task-loop 联动，本切片外）：全部落 completed。
    fn complete_all_goals(&self, slug: &str) {
        self.conn
            .execute(
                "UPDATE spec_goals SET goal_status = 'completed'
                 WHERE spec_id = (SELECT id FROM spec_specs WHERE slug = ?1)",
                [slug],
            )
            .expect("seed goal statuses");
    }

    fn second_status(&self, slug: &str) -> String {
        self.second_connection()
            .query_row(
                "SELECT spec_status FROM spec_specs WHERE slug = ?1",
                [slug],
                |r| r.get::<_, String>(0),
            )
            .expect("second status")
    }

    /// 第二连接读某 slug 的台账边序对（created_at 序；同事务同时间戳行排序
    /// 不稳定，断言前排序归一为集合视图）。
    fn second_ledger(&self, slug: &str) -> Vec<(String, String)> {
        let conn2 = self.second_connection();
        let mut stmt = conn2
            .prepare(
                "SELECT t.from_status, t.to_status FROM spec_transitions t
                 JOIN spec_specs s ON s.id = t.entity_id
                 WHERE t.entity_kind = 'spec' AND s.slug = ?1
                 ORDER BY t.created_at, t.id",
            )
            .expect("prepare ledger");
        let mut edges: Vec<(String, String)> = stmt
            .query_map([slug], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("query ledger")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("ledger rows");
        edges.sort();
        edges
    }
}

#[cfg(test)]
fn code_of(err: &SpecError) -> &'static str {
    err.code.as_str()
}

/// 场景：非法边拒绝且零写（现值不动、台账零行）。
#[test]
fn transition_rejects_illegal_edge_zero_writes() {
    let h = Harness::new();
    h.seed();
    for to in [
        SpecStatus::Approved,
        SpecStatus::Completed,
        SpecStatus::InProgress,
    ] {
        let err = h
            .service()
            .transition_spec(
                &TransitionSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "demo-spec".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                NOW,
            )
            .expect_err("illegal edge");
        assert_eq!(code_of(&err), "ERR_SPEC_ILLEGAL_TRANSITION");
    }
    assert_eq!(h.second_status("demo-spec"), "draft");
    assert_eq!(h.second_ledger("demo-spec"), Vec::<(String, String)>::new());
}

/// 场景：须附理由的边缺理由即拒（驳回、废弃两支），零落库零台账。
#[test]
fn transition_rejects_note_required_edges_without_note() {
    let h = Harness::new();
    h.seed();
    let service = h.service();
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(1),
        )
        .expect("to review");
    // 驳回边（awaiting_approval → draft）缺理由
    let err = service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::Draft,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(2),
        )
        .expect_err("reject without note");
    assert_eq!(code_of(&err), "ERR_SPEC_REJECT_NOTE_REQUIRED");
    // 废弃边（draft → discarded）缺理由
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::Draft,
                note: Some("返工完成".to_owned()),
                actor: TransitionActor::Ui,
            },
            ts_at(3),
        )
        .expect("reject with note");
    let err = service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::Discarded,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(4),
        )
        .expect_err("discard without note");
    assert_eq!(code_of(&err), "ERR_SPEC_REJECT_NOTE_REQUIRED");
    // 两次拒绝均零写：现值仍在 draft，台账恰两次合法流转
    assert_eq!(h.second_status("demo-spec"), "draft");
    assert_eq!(
        h.second_ledger("demo-spec"),
        vec![
            ("awaiting_approval".to_owned(), "draft".to_owned()),
            ("draft".to_owned(), "awaiting_approval".to_owned()),
        ]
    );
}

/// 场景：合法流转现值与台账同一事务两写——另一连接只见提交后的终态。
#[test]
fn transition_two_writes_land_atomically_for_second_connection() {
    let h = Harness::new();
    h.seed();
    h.transition("demo-spec", SpecStatus::AwaitingApproval, 1, None);
    assert_eq!(h.second_status("demo-spec"), "awaiting_approval");
    assert_eq!(
        h.second_ledger("demo-spec"),
        vec![("draft".to_owned(), "awaiting_approval".to_owned())]
    );
}

/// 场景：挂链的规格废弃时同事务摘链——milestone_id 落 NULL，台账恰一条；
/// 未挂链的废弃行为一致，不触发摘链第三写。
#[test]
fn discard_unlinks_milestone_in_same_transaction() {
    let h = Harness::new();
    h.seed_milestone("ms-1");
    let mut input = Harness::valid_input();
    input.milestone_id = Some("ms-1".to_owned());
    h.service().create_spec(&input, NOW).expect("create");
    h.transition("demo-spec", SpecStatus::Discarded, 1, Some("不再需要"));
    let conn2 = h.second_connection();
    let (status, milestone_id): (String, Option<String>) = conn2
        .query_row(
            "SELECT spec_status, milestone_id FROM spec_specs WHERE slug = 'demo-spec'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("row");
    assert_eq!(status, "discarded");
    assert_eq!(milestone_id, None);
    assert_eq!(
        h.second_ledger("demo-spec"),
        vec![("draft".to_owned(), "discarded".to_owned())]
    );
    // 未挂链支：废弃照常落终态，台账同样恰一条
    let mut bare = Harness::valid_input();
    bare.slug = "bare-spec".to_owned();
    h.service().create_spec(&bare, NOW).expect("create bare");
    h.transition("bare-spec", SpecStatus::Discarded, 2, Some("裁剪"));
    assert_eq!(h.second_status("bare-spec"), "discarded");
    assert_eq!(
        h.second_ledger("bare-spec"),
        vec![("draft".to_owned(), "discarded".to_owned())]
    );
}

/// 场景：批准时 Goals 已全部完成 → 同事务连写 approved → in_progress →
/// awaiting_acceptance 两跳、各带台账行（note 恒空、actor 透传操作者）；
/// 另一连接只见连跳后的终态快照。
#[test]
fn approved_with_all_goals_completed_double_hops_in_one_transaction() {
    let h = Harness::new();
    h.seed();
    h.transition("demo-spec", SpecStatus::AwaitingApproval, 1, None);
    h.complete_all_goals("demo-spec");
    h.transition("demo-spec", SpecStatus::Approved, 2, None);
    assert_eq!(h.second_status("demo-spec"), "awaiting_acceptance");
    let edges = h.second_ledger("demo-spec");
    assert!(edges.contains(&("awaiting_approval".to_owned(), "approved".to_owned())));
    assert!(edges.contains(&("approved".to_owned(), "in_progress".to_owned())));
    assert!(edges.contains(&("in_progress".to_owned(), "awaiting_acceptance".to_owned())));
    assert_eq!(edges.len(), 4);
    // 两跳台账行：note 恒空、actor 透传流转操作者
    let conn2 = h.second_connection();
    let mut stmt = conn2
        .prepare(
            "SELECT to_status, note, actor FROM spec_transitions
             WHERE entity_kind = 'spec'
               AND to_status IN ('in_progress', 'awaiting_acceptance')
             ORDER BY created_at, id",
        )
        .expect("prepare hops");
    let mut hops: Vec<(String, Option<String>, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("query hops")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("hop rows");
    hops.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        hops,
        vec![
            ("awaiting_acceptance".to_owned(), None, "ui".to_owned()),
            ("in_progress".to_owned(), None, "ui".to_owned()),
        ]
    );
}

/// 场景：批准时 Goals 未全部完成（pending 在场）→ 不连跳，停在 approved。
#[test]
fn approved_with_incomplete_goals_stays_approved_without_hops() {
    let h = Harness::new();
    h.seed();
    h.transition("demo-spec", SpecStatus::AwaitingApproval, 1, None);
    h.transition("demo-spec", SpecStatus::Approved, 2, None);
    assert_eq!(h.second_status("demo-spec"), "approved");
    assert_eq!(h.second_ledger("demo-spec").len(), 2);
}

/// 场景：另一连接在本次流转读现值之后、写入之前完成一次流转——本次流转在写事务内
/// 重读现值判边被拒（ERR_SPEC_ILLEGAL_TRANSITION），台账恰一条（来自外部连接），
/// 零重复台账行。
#[test]
fn transition_after_concurrent_external_write_is_rejected_without_duplicate_ledger() {
    let h = Harness::new();
    h.seed();
    // 连接一：事务外读到现值 draft（旧实现基于这份过期快照判边）。
    let stale = Repos::new(&h.conn)
        .specs
        .get_by_slug(KEY, "demo-spec")
        .expect("read")
        .expect("row");
    assert_eq!(stale.status, SpecStatus::Draft);
    // 连接二：完成一次流转（draft → awaiting_approval）并提交。
    let conn2 = h.second_writable_connection();
    let writer = FsDocWriter {
        project_root: h.dir.path().to_path_buf(),
    };
    SpecService::new(&conn2, &writer)
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(1),
        )
        .expect("conn2 transition");
    // 连接一：携带过期快照继续写同一目标边——现值已变，拒绝且零新增台账。
    let err = h
        .service()
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(2),
        )
        .expect_err("stale transition rejected");
    assert_eq!(code_of(&err), "ERR_SPEC_ILLEGAL_TRANSITION");
    assert_eq!(h.second_status("demo-spec"), "awaiting_approval");
    assert_eq!(
        h.second_ledger("demo-spec"),
        vec![("draft".to_owned(), "awaiting_approval".to_owned())]
    );
}

/// 场景：UPDATE 带旧状态条件兜底——现值与旧状态不符时影响行数为零，匹配时正常改写。
#[test]
fn status_update_with_stale_from_value_touches_zero_rows() {
    let h = Harness::new();
    let row = h.seed();
    let repos = Repos::new(&h.conn);
    let ts = "2026-11-18T00:00:00.000Z";
    // 现值 draft ≠ 旧状态 awaiting_approval → 零行改写。
    assert!(
        !repos
            .specs
            .update_status(
                &row.id,
                SpecStatus::AwaitingApproval,
                SpecStatus::Approved,
                ts
            )
            .expect("guarded update")
    );
    assert_eq!(h.second_status("demo-spec"), "draft");
    // 现值 draft = 旧状态 draft → 改写命中。
    assert!(
        repos
            .specs
            .update_status(&row.id, SpecStatus::Draft, SpecStatus::AwaitingApproval, ts)
            .expect("guarded update")
    );
    assert_eq!(h.second_status("demo-spec"), "awaiting_approval");
}
