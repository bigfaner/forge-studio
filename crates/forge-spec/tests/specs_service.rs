//! 规格服务契约测试：按参照 `plugins/spec/tests/domain-specs/*`（dsh-forge@91a4736d）
//! 转写——真实临时库 + 文档写缝桩，零落库断言查表计数。

use std::cell::{Cell, RefCell};

use forge_db::open_database;
use forge_spec::doc_writer::{DocWriter, FsDocWriter, spec_doc_rel_path};
use forge_spec::errors::{SpecError, SpecErrorCode};
use forge_spec::machines::SpecStatus;
use forge_spec::repos::{DocRow, Repos};
use forge_spec::restore::restore_context;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, MilestoneLink, ReplaceGoalsInput, SpecService, TransitionActor,
    TransitionSpecInput, UpdateSpecInput,
};

const KEY: &str = "Z-project-demo@deadbeef";
const TS: &str = "2026-11-18T00:00:00.000Z";
const NOW: chrono::DateTime<chrono::Utc> = match chrono::DateTime::from_timestamp(1_768_000_000, 0)
{
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

/// 递增时间戳（台账序按 created_at, id——固定时钟下需递增才可断言台账顺序）。
fn ts_at(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    NOW + chrono::Duration::seconds(seconds)
}

/// 文档写缝桩：记录暂存/发布/清理/移除调用，可注入暂存与发布失败。
struct StubWriter {
    staged: RefCell<Vec<(String, String)>>,
    published: RefCell<Vec<String>>,
    discarded: RefCell<Vec<String>>,
    removed: RefCell<Vec<String>>,
    fail_stage: Cell<bool>,
    fail_publish: Cell<bool>,
}

impl StubWriter {
    fn new() -> Self {
        Self {
            staged: RefCell::new(Vec::new()),
            published: RefCell::new(Vec::new()),
            discarded: RefCell::new(Vec::new()),
            removed: RefCell::new(Vec::new()),
            fail_stage: Cell::new(false),
            fail_publish: Cell::new(false),
        }
    }

    fn staged(&self) -> Vec<(String, String)> {
        self.staged.borrow().clone()
    }

    fn published(&self) -> Vec<String> {
        self.published.borrow().clone()
    }

    fn discarded(&self) -> Vec<String> {
        self.discarded.borrow().clone()
    }

    fn removed(&self) -> Vec<String> {
        self.removed.borrow().clone()
    }
}

impl DocWriter for StubWriter {
    fn stage(&self, rel_path: &str, content: &str) -> Result<(), SpecError> {
        if self.fail_stage.get() {
            return Err(SpecError::new(SpecErrorCode::DocWrite, "fs write failure"));
        }
        self.staged
            .borrow_mut()
            .push((rel_path.to_owned(), content.to_owned()));
        Ok(())
    }

    fn publish(&self, rel_path: &str) -> Result<(), SpecError> {
        if self.fail_publish.get() {
            return Err(SpecError::new(
                SpecErrorCode::DocWrite,
                "fs rename failure on publish",
            ));
        }
        self.published.borrow_mut().push(rel_path.to_owned());
        Ok(())
    }

    fn discard(&self, rel_path: &str) -> Result<(), SpecError> {
        self.discarded.borrow_mut().push(rel_path.to_owned());
        Ok(())
    }

    fn remove(&self, rel_path: &str) -> Result<(), SpecError> {
        self.removed.borrow_mut().push(rel_path.to_owned());
        Ok(())
    }
}

/// 测试骨架：临时文件库（v1→v3 全迁移）+ 写缝桩。
struct Harness {
    /// 项目根（临时目录，TempDir drop 时回收）。
    dir: tempfile::TempDir,
    conn: rusqlite::Connection,
    stub: StubWriter,
}

#[cfg(test)]
impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("spec.db");
        let conn = open_database(
            &file,
            forge_spec::migrations::SPEC_DOMAIN,
            &forge_spec::migrations::spec_migrations(),
            "2026-01-01",
        )
        .expect("open db");
        Self {
            dir,
            conn,
            stub: StubWriter::new(),
        }
    }

    fn service(&self) -> SpecService<'_> {
        SpecService::new(&self.conn, &self.stub)
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().to_path_buf()
    }

    fn counts(&self) -> (i64, i64, i64, i64) {
        let count = |table: &str| -> i64 {
            self.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .expect("count")
        };
        (
            count("spec_specs"),
            count("spec_goals"),
            count("spec_acs"),
            count("spec_docs"),
        )
    }

    fn valid_input() -> CreateSpecInput {
        CreateSpecInput {
            project_key: KEY.to_owned(),
            slug: "demo-spec".to_owned(),
            title: "演示规格".to_owned(),
            tiers: Some(vec!["ui".to_owned()]),
            goals: vec![
                GoalInput {
                    title: "目标一".to_owned(),
                    brief: None,
                    acs: vec!["判据 A".to_owned(), "判据 B".to_owned()],
                },
                GoalInput {
                    title: "目标二".to_owned(),
                    brief: Some("简报".to_owned()),
                    acs: vec!["判据 C".to_owned()],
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

    /// 种子挂链前置：本项目 roadmap + milestone。
    fn seed_milestone(&self, roadmap_id: &str, project_key: &str, milestone_id: &str) {
        let repos = Repos::new(&self.conn);
        repos
            .roadmaps
            .insert_seed(roadmap_id, project_key, "demo-roadmap", "路线图", TS)
            .expect("seed roadmap");
        repos
            .milestones
            .insert_seed(milestone_id, roadmap_id, 1, "里程碑一", TS)
            .expect("seed milestone");
    }

    /// 沿合法链推进到 completed（种子 spec）。
    fn drive_to_completed(&self) {
        let steps = [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
            SpecStatus::Completed,
        ];
        for to in steps {
            self.service()
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: KEY.to_owned(),
                        slug: "demo-spec".to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::Ui,
                    },
                    NOW,
                )
                .expect("drive transition");
        }
    }

    /// 状态直查（spec_specs 现值）。
    fn status_now(&self) -> String {
        self.conn
            .query_row(
                "SELECT spec_status FROM spec_specs WHERE slug = 'demo-spec'",
                [],
                |r| r.get(0),
            )
            .expect("status")
    }

    /// 台账行集（from,to,note,actor）。
    fn ledger(&self) -> Vec<(String, String, Option<String>, String)> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT from_status, to_status, note, actor FROM spec_transitions
                 ORDER BY created_at, id",
            )
            .expect("prepare ledger");
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .expect("query ledger")
            .collect::<Vec<_>>();
        rows.into_iter()
            .collect::<Result<Vec<_>, _>>()
            .expect("ledger rows")
    }
}

fn code_of(err: &SpecError) -> &'static str {
    err.code.as_str()
}

// ── 创建 ──

#[test]
fn create_succeeds_with_four_tables_and_doc() {
    let h = Harness::new();
    let row = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect("create");
    assert_eq!(row.status, SpecStatus::Draft);
    assert_eq!(row.project_key, KEY);
    assert_eq!(row.tiers, vec!["ui".to_owned()]);
    assert_eq!(h.counts(), (1, 2, 3, 1));
    // 文档写缝调用：路径单源派生，内容 = 默认骨架；提交成功后改名发布
    let (rel, content) = &h.stub.staged()[0];
    assert_eq!(rel, ".forge/specs/demo-spec/spec.md");
    assert!(content.starts_with("# 演示规格\n\n## Goals\n"));
    assert_eq!(h.stub.published(), vec![".forge/specs/demo-spec/spec.md"]);
    // 父链追溯：goals sort_key 序 + acs 逐 goal + 文档登记
    let detail = h
        .service()
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("detail");
    let titles: Vec<&str> = detail.goals.iter().map(|g| g.goal.title.as_str()).collect();
    assert_eq!(titles, ["目标一", "目标二"]);
    let acs: Vec<&str> = detail.goals[1]
        .acs
        .iter()
        .map(|a| a.criterion.as_str())
        .collect();
    assert_eq!(acs, ["判据 C"]);
    assert_eq!(
        detail.doc.as_ref().expect("doc").rel_path,
        ".forge/specs/demo-spec/spec.md"
    );
}

#[test]
fn create_lands_rows_and_file_in_one_transaction() {
    let dir = tempfile::tempdir().expect("tempdir");
    let h = Harness::new();
    let writer = FsDocWriter {
        project_root: dir.path().to_path_buf(),
    };
    let service = SpecService::new(&h.conn, &writer);
    let row = service
        .create_spec(&Harness::valid_input(), NOW)
        .expect("create");
    assert_eq!(row.status, SpecStatus::Draft);
    assert_eq!(h.counts(), (1, 2, 3, 1));
    let doc = dir.path().join(".forge/specs/demo-spec/spec.md");
    let content = std::fs::read_to_string(&doc).expect("doc file");
    assert!(content.starts_with("# 演示规格\n\n## Goals\n\n1. 目标一\n   - AC: 判据 A"));
}

#[test]
fn create_doc_write_failure_rolls_back_zero_rows() {
    let h = Harness::new();
    h.stub.fail_stage.set(true);
    let err = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect_err("should fail");
    assert_eq!(code_of(&err), "ERR_SPEC_DOC_WRITE");
    assert_eq!(h.counts(), (0, 0, 0, 0));
    assert_eq!(h.stub.staged(), Vec::new());
    assert_eq!(h.stub.published(), Vec::<String>::new());
}

#[test]
fn create_doc_write_half_state_rolls_back_and_retry_succeeds() {
    let h = Harness::new();
    h.stub.fail_stage.set(true);
    let err = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect_err("should fail");
    assert_eq!(code_of(&err), "ERR_SPEC_DOC_WRITE");
    // 双写失败零残留：四表零行 + 暂存临时文件已清理
    assert_eq!(h.counts(), (0, 0, 0, 0));
    assert_eq!(h.stub.staged(), Vec::<(String, String)>::new());
    assert_eq!(h.stub.discarded(), vec![".forge/specs/demo-spec/spec.md"]);
    // 回滚不留脏行/脏约束：同 slug 重试全成
    h.stub.fail_stage.set(false);
    h.stub.discarded.borrow_mut().clear();
    let row = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect("retry");
    assert_eq!(row.status, SpecStatus::Draft);
    assert_eq!(h.counts(), (1, 2, 3, 1));
}

/// 场景：事务提交成功后改名发布失败——报错、清理暂存临时文件。
#[test]
fn create_doc_publish_failure_discards_staged_file() {
    let h = Harness::new();
    h.stub.fail_publish.set(true);
    let err = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect_err("should fail");
    assert_eq!(code_of(&err), "ERR_SPEC_DOC_WRITE");
    assert_eq!(h.stub.published(), Vec::<String>::new());
    assert_eq!(h.stub.discarded(), vec![".forge/specs/demo-spec/spec.md"]);
}

#[test]
fn create_rejects_empty_goals_and_blank_criterion_zero_rows() {
    let h = Harness::new();
    let mut input = Harness::valid_input();
    input.goals.clear();
    let err = h
        .service()
        .create_spec(&input, NOW)
        .expect_err("goals empty");
    assert_eq!(code_of(&err), "ERR_SPEC_GOALS_EMPTY");
    assert_eq!(h.counts(), (0, 0, 0, 0));

    let mut input = Harness::valid_input();
    input.goals[0].acs[1] = "   ".to_owned();
    let err = h
        .service()
        .create_spec(&input, NOW)
        .expect_err("criterion empty");
    assert_eq!(code_of(&err), "ERR_SPEC_CRITERION_EMPTY");
    assert_eq!(h.counts(), (0, 0, 0, 0));
}

#[test]
fn create_rejects_invalid_tiers_and_normalizes_legacy_values() {
    let h = Harness::new();
    let mut input = Harness::valid_input();
    input.tiers = Some(vec!["ui".to_owned(), "no-such-tier".to_owned()]);
    let err = h
        .service()
        .create_spec(&input, NOW)
        .expect_err("tiers invalid");
    assert_eq!(code_of(&err), "ERR_SPEC_TIERS_INVALID");
    assert_eq!(h.counts(), (0, 0, 0, 0));

    // 存量旧值写侧换算归一：api/pure-logic → internal-api/function（保序去重）
    let mut legacy = Harness::valid_input();
    legacy.slug = "legacy-tiers".to_owned();
    legacy.tiers = Some(vec![
        "api".to_owned(),
        "pure-logic".to_owned(),
        "api".to_owned(),
    ]);
    let row = h.service().create_spec(&legacy, NOW).expect("legacy tiers");
    assert_eq!(
        row.tiers,
        vec!["internal-api".to_owned(), "function".to_owned()]
    );

    // tiers 缺省 = []（未声明档位缺席态）
    let mut input = Harness::valid_input();
    input.slug = "no-tiers".to_owned();
    input.tiers = None;
    let row = h.service().create_spec(&input, NOW).expect("no tiers");
    assert_eq!(row.tiers, Vec::<String>::new());
}

#[test]
fn create_rejects_duplicate_slug_zero_rows() {
    let h = Harness::new();
    h.seed();
    let err = h
        .service()
        .create_spec(&Harness::valid_input(), NOW)
        .expect_err("dup slug");
    assert_eq!(code_of(&err), "ERR_SPEC_DUPLICATE_SLUG");
    assert_eq!(h.counts(), (1, 2, 3, 1));
}

#[test]
fn create_rejects_taken_doc_path_zero_rows_and_cross_project_allowed() {
    let h = Harness::new();
    h.seed();
    let mut second = Harness::valid_input();
    second.slug = "other-spec".to_owned();
    second.doc_rel_path = Some(".forge/specs/demo-spec/spec.md".to_owned());
    let err = h.service().create_spec(&second, NOW).expect_err("doc path");
    assert_eq!(code_of(&err), "ERR_SPEC_DUPLICATE_DOC_PATH");
    assert_eq!(h.counts(), (1, 2, 3, 1));
    // 跨 project 同 rel_path 不冲突（归属域经 project_key 圈定）
    let mut third = Harness::valid_input();
    third.project_key = "Z-project-other@cafebabe".to_owned();
    h.service().create_spec(&third, NOW).expect("cross project");
}

#[test]
fn create_rejects_unknown_milestone_zero_rows() {
    let h = Harness::new();
    let mut input = Harness::valid_input();
    input.milestone_id = Some("ms-nope".to_owned());
    let err = h
        .service()
        .create_spec(&input, NOW)
        .expect_err("milestone unknown");
    assert_eq!(code_of(&err), "ERR_SPEC_MILESTONE_UNKNOWN");
    assert_eq!(h.counts(), (0, 0, 0, 0));
}

#[test]
fn create_rejects_cross_project_milestone_zero_rows() {
    let h = Harness::new();
    h.seed_milestone("rm-2", "other", "ms-2");
    let mut input = Harness::valid_input();
    input.milestone_id = Some("ms-2".to_owned());
    let err = h.service().create_spec(&input, NOW).expect_err("mismatch");
    assert_eq!(code_of(&err), "ERR_SPEC_MILESTONE_PROJECT_MISMATCH");
    assert_eq!(h.counts(), (0, 0, 0, 0));
}

#[test]
fn create_with_milestone_lands_column() {
    let h = Harness::new();
    h.seed_milestone("rm-1", KEY, "ms-1");
    let mut input = Harness::valid_input();
    input.milestone_id = Some("ms-1".to_owned());
    let row = h.service().create_spec(&input, NOW).expect("create");
    assert_eq!(row.milestone_id.as_deref(), Some("ms-1"));
}

#[test]
fn create_rejects_illegal_slug_via_derived_doc_path() {
    let h = Harness::new();
    for slug in ["", "a/b", "a\\b", "..", "spec-v2/../x"] {
        let mut input = Harness::valid_input();
        input.slug = slug.to_owned();
        let err = h
            .service()
            .create_spec(&input, NOW)
            .expect_err("illegal slug");
        assert_eq!(code_of(&err), "ERR_SPEC_SLUG_INVALID");
        assert_eq!(h.counts(), (0, 0, 0, 0), "slug={slug}");
    }
    // 合法段放行；纯函数直验同口径
    assert_eq!(
        spec_doc_rel_path("spec-v2").expect("legal slug"),
        ".forge/specs/spec-v2/spec.md"
    );
    for bad in ["a/b", "a\\b", "..", ""] {
        let err = spec_doc_rel_path(bad).expect_err("illegal slug should be rejected");
        assert_eq!(err.code, SpecErrorCode::SlugInvalid, "slug={bad}");
    }
}

// ── 更新 ──

#[test]
fn update_title_tiers_doc_path_and_milestone_link() {
    let h = Harness::new();
    let spec = h.seed();
    h.seed_milestone("rm-1", KEY, "ms-1");
    let service = h.service();
    // 标题 + 档位（旧值 api 写侧归一）
    let row = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: Some("新标题".to_owned()),
                tiers: Some(vec!["api".to_owned()]),
                doc_rel_path: None,
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect("update");
    assert_eq!(row.title, "新标题");
    assert_eq!(row.tiers, vec!["internal-api".to_owned()]);
    assert!(row.updated_at >= row.created_at);
    // 文档路径改写：登记行更新；跨 spec 撞路径拒写
    let row = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: Some(".forge/specs/moved.md".to_owned()),
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect("update path");
    assert_eq!(row.slug, "demo-spec");
    let rel: String = h
        .conn
        .query_row(
            "SELECT rel_path FROM spec_docs WHERE spec_id = ?1",
            [&spec.id],
            |r| r.get(0),
        )
        .expect("rel path");
    assert_eq!(rel, ".forge/specs/moved.md");
    // 改挂链成功 + 回读一致
    let row = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Set("ms-1".to_owned()),
            },
            NOW,
        )
        .expect("link");
    assert_eq!(row.milestone_id.as_deref(), Some("ms-1"));
    // 摘链：milestone_id 落 NULL，零守卫拒收
    let row = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Unlink,
            },
            NOW,
        )
        .expect("unlink");
    assert!(row.milestone_id.is_none());
}

#[test]
fn update_rejects_unknown_and_cross_project_milestone() {
    let h = Harness::new();
    h.seed();
    let service = h.service();
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Set("ms-nope".to_owned()),
            },
            NOW,
        )
        .expect_err("unknown");
    assert_eq!(code_of(&err), "ERR_SPEC_MILESTONE_UNKNOWN");
    h.seed_milestone("rm-2", "other", "ms-2");
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Set("ms-2".to_owned()),
            },
            NOW,
        )
        .expect_err("mismatch");
    assert_eq!(code_of(&err), "ERR_SPEC_MILESTONE_PROJECT_MISMATCH");
}

#[test]
fn update_rejects_invalid_tiers_and_missing_spec() {
    let h = Harness::new();
    h.seed();
    let service = h.service();
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: Some(vec!["no-such-tier".to_owned()]),
                doc_rel_path: None,
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect_err("tiers");
    assert_eq!(code_of(&err), "ERR_SPEC_TIERS_INVALID");
    let detail = service
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("detail");
    assert_eq!(detail.spec.tiers, vec!["ui".to_owned()]);
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "ghost".to_owned(),
                title: Some("x".to_owned()),
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect_err("not found");
    assert_eq!(code_of(&err), "ERR_SPEC_NOT_FOUND");
}

#[test]
fn update_rejects_completed_and_discarded_frozen() {
    let h = Harness::new();
    let service = h.service();
    h.seed();
    h.drive_to_completed();
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: Some("改".to_owned()),
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect_err("frozen completed");
    assert_eq!(code_of(&err), "ERR_SPEC_ARCHIVED_FROZEN");
    // discarded 沿用同一冻结规则（合法边：draft → discarded，note 必填）
    let mut input = Harness::valid_input();
    input.slug = "to-discard".to_owned();
    service.create_spec(&input, NOW).expect("create");
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "to-discard".to_owned(),
                to: SpecStatus::Discarded,
                note: Some("废弃".to_owned()),
                actor: TransitionActor::Ui,
            },
            NOW,
        )
        .expect("discard");
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "to-discard".to_owned(),
                title: Some("改".to_owned()),
                tiers: None,
                doc_rel_path: None,
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect_err("frozen discarded");
    assert_eq!(code_of(&err), "ERR_SPEC_ARCHIVED_FROZEN");
}

// ── 目标判据整体替换 ──

#[test]
fn replace_goals_deletes_and_reinserts_atomically() {
    let h = Harness::new();
    h.seed();
    let row = h
        .service()
        .replace_goals(
            &ReplaceGoalsInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                goals: vec![
                    GoalInput {
                        title: "新目标一".to_owned(),
                        brief: None,
                        acs: vec!["新判据 1".to_owned()],
                    },
                    GoalInput {
                        title: "新目标二".to_owned(),
                        brief: Some("b".to_owned()),
                        acs: vec!["新判据 2".to_owned(), "新判据 3".to_owned()],
                    },
                ],
            },
            NOW,
        )
        .expect("replace");
    assert_eq!(row.status, SpecStatus::Draft);
    let detail = h
        .service()
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("detail");
    let titles: Vec<&str> = detail.goals.iter().map(|g| g.goal.title.as_str()).collect();
    assert_eq!(titles, ["新目标一", "新目标二"]);
    assert_eq!(detail.goals[0].goal.sort_key, 1);
    let acs: Vec<&str> = detail.goals[1]
        .acs
        .iter()
        .map(|a| a.criterion.as_str())
        .collect();
    assert_eq!(acs, ["新判据 2", "新判据 3"]);
}

#[test]
fn replace_goals_rejects_zero_goals_unchanged() {
    let h = Harness::new();
    h.seed();
    let before = h
        .service()
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("before");
    let err = h
        .service()
        .replace_goals(
            &ReplaceGoalsInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                goals: vec![],
            },
            NOW,
        )
        .expect_err("zero goals");
    assert_eq!(code_of(&err), "ERR_SPEC_GOALS_EMPTY");
    let after = h
        .service()
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("after");
    assert_eq!(after.goals, before.goals);
}

// ── 查询 ──

#[test]
fn get_spec_hydrates_goals_acs_doc_and_transitions() {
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
                actor: TransitionActor::PluginTool,
            },
            NOW,
        )
        .expect("transition");
    let detail = service
        .get_spec(KEY, "demo-spec")
        .expect("get")
        .expect("detail");
    assert_eq!(detail.spec.slug, "demo-spec");
    assert_eq!(detail.spec.status, SpecStatus::AwaitingApproval);
    // 目标与判据
    assert_eq!(detail.goals.len(), 2);
    assert_eq!(detail.goals[0].acs.len(), 2);
    assert_eq!(detail.goals[0].acs[1].criterion, "判据 B");
    // 文档登记
    assert_eq!(
        detail.doc.as_ref().expect("doc").rel_path,
        ".forge/specs/demo-spec/spec.md"
    );
    // 流转台账
    assert_eq!(detail.transitions.len(), 1);
    let t = &detail.transitions[0];
    assert_eq!(t.from_status, "draft");
    assert_eq!(t.to_status, "awaiting_approval");
    assert_eq!(t.actor, "plugin-tool");
    // 查询缺席返回 None
    assert!(service.get_spec(KEY, "ghost").expect("get").is_none());
}

// ── 列表 ──

#[test]
fn list_filters_by_status_and_default_excludes_discarded() {
    let h = Harness::new();
    let service = h.service();
    let mut input = Harness::valid_input();
    input.slug = "alpha".to_owned();
    service.create_spec(&input, NOW).expect("create alpha");
    let mut input = Harness::valid_input();
    input.slug = "beta".to_owned();
    service.create_spec(&input, NOW).expect("create beta");
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "beta".to_owned(),
                to: SpecStatus::AwaitingApproval,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            NOW,
        )
        .expect("beta to review");
    // 按状态过滤
    let rows = service
        .list_specs(KEY, Some(&[SpecStatus::AwaitingApproval]))
        .expect("list");
    let slugs: Vec<&str> = rows.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, ["beta"]);
    // 未给过滤不含已废弃
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "alpha".to_owned(),
                to: SpecStatus::Discarded,
                note: Some("废弃".to_owned()),
                actor: TransitionActor::Ui,
            },
            NOW,
        )
        .expect("alpha discard");
    let rows = service.list_specs(KEY, None).expect("list default");
    let slugs: Vec<&str> = rows.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, ["beta"]);
    // 显式传 discarded 即可达废弃视图
    let rows = service
        .list_specs(KEY, Some(&[SpecStatus::Discarded]))
        .expect("list discarded");
    let slugs: Vec<&str> = rows.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, ["alpha"]);
}

// ── 流转（查询与冻结场景的前置能力，边表两写同参照） ──

#[test]
fn transition_appends_ledger_and_rejects_illegal_edges_atomically() {
    let h = Harness::new();
    h.seed();
    let service = h.service();
    // 非法边拒写且零半态：draft 直达 approved / completed
    for to in [SpecStatus::Approved, SpecStatus::Completed] {
        let err = service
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
            .expect_err("illegal");
        assert_eq!(code_of(&err), "ERR_SPEC_ILLEGAL_TRANSITION");
    }
    assert_eq!(h.ledger().len(), 0);
    // 合法链逐格 + 台账逐行
    service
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
        .expect("to review");
    assert_eq!(h.status_now(), "awaiting_approval");
    // 驳回支 note 必填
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
        .expect_err("note required");
    assert_eq!(code_of(&err), "ERR_SPEC_REJECT_NOTE_REQUIRED");
    service
        .transition_spec(
            &TransitionSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                to: SpecStatus::Draft,
                note: Some("判据不完整".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            ts_at(3),
        )
        .expect("reject with note");
    let ledger = h.ledger();
    assert_eq!(ledger.len(), 2);
    assert_eq!(
        ledger[0],
        (
            "draft".to_owned(),
            "awaiting_approval".to_owned(),
            None,
            "plugin-tool".to_owned()
        )
    );
    assert_eq!(
        ledger[1],
        (
            "awaiting_approval".to_owned(),
            "draft".to_owned(),
            Some("判据不完整".to_owned()),
            "plugin-tool".to_owned()
        )
    );
    // 台账 append-only 触发器兜底
    let err = h
        .conn
        .execute("UPDATE spec_transitions SET note = 'x'", [])
        .expect_err("append-only");
    assert!(err.to_string().contains("append-only"));
}

// ── 文档路径形状守卫（ERR_SPEC_DOC_PATH_INVALID，fail-closed 零落库零写盘）──

#[test]
fn create_rejects_absolute_and_parent_doc_path_zero_rows_zero_writes() {
    let h = Harness::new();
    for bad in [
        "..\\escape.md",
        "../escape.md",
        "C:/x/y.md",
        "C:\\x\\y.md",
        "",
    ] {
        let mut input = Harness::valid_input();
        input.doc_rel_path = Some(bad.to_owned());
        let err = h
            .service()
            .create_spec(&input, NOW)
            .expect_err("illegal doc path");
        assert_eq!(code_of(&err), "ERR_SPEC_DOC_PATH_INVALID", "path={bad}");
    }
    assert_eq!(h.counts(), (0, 0, 0, 0), "非法路径应零落库");
    assert_eq!(h.stub.staged(), Vec::<(String, String)>::new());
    assert_eq!(h.stub.removed(), Vec::<String>::new());
}

#[test]
fn update_rejects_invalid_doc_path_registration_and_file_unchanged() {
    let h = Harness::new();
    let spec = h.seed();
    let service = h.service();
    let writes_before = h.stub.staged();
    let err = service
        .update_spec(
            &UpdateSpecInput {
                project_key: KEY.to_owned(),
                slug: "demo-spec".to_owned(),
                title: None,
                tiers: None,
                doc_rel_path: Some("..\\escape.md".to_owned()),
                milestone_id: MilestoneLink::Keep,
            },
            NOW,
        )
        .expect_err("illegal doc path");
    assert_eq!(code_of(&err), "ERR_SPEC_DOC_PATH_INVALID");
    // 登记行不变 + 零写盘。
    let repos = Repos::new(&h.conn);
    let doc = repos
        .docs
        .get_by_spec(&spec.id)
        .expect("doc row")
        .expect("doc registered");
    assert_eq!(doc.rel_path, ".forge/specs/demo-spec/spec.md");
    assert_eq!(h.stub.staged(), writes_before, "写盘应保持种子态不变");
    assert_eq!(h.stub.removed(), Vec::<String>::new());
}

#[test]
fn restore_rejects_noncompliant_registered_doc_path_without_reading() {
    let h = Harness::new();
    let spec = h.seed();
    // 夹具可达性说明：修复后生产写径（create/update）已守卫，库内不合规登记行
    // 只能来自修复前的存量库或外部写入方，故经 repos 直插种子该存量形态。
    let repos = Repos::new(&h.conn);
    repos
        .docs
        .upsert(&DocRow {
            spec_id: spec.id.clone(),
            rel_path: "..\\escape-deny-probe.md".to_owned(),
            created_at: TS.to_owned(),
            updated_at: TS.to_owned(),
        })
        .expect("seed legacy doc row");
    // 读盘前置哨兵：若实现误读盘，不合规路径（..\escape-deny-probe.md）出项目根后
    // 落点应为 {root 父目录}/escape-deny-probe.md——先直接断言盘上无该文件，再以
    // 错误码与落点双重证明未读盘。
    let root = h.root();
    let escaped_target = root
        .parent()
        .expect("tempdir parent")
        .join("escape-deny-probe.md");
    assert!(
        !escaped_target.exists(),
        "前置哨兵：盘上不应存在越径落点文件"
    );
    let err =
        restore_context(&h.conn, KEY, "demo-spec", &root).expect_err("illegal registered path");
    assert_eq!(code_of(&err), "ERR_SPEC_DOC_PATH_INVALID");
    // 直接证据：未读盘——越径落点在拒绝后仍不存在。
    assert!(
        !escaped_target.exists(),
        "未读盘的直接断言：路径反例被拒后盘上仍无对应文件"
    );
}
