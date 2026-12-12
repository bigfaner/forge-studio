//! 里程碑服务契约测试：真实临时库（v1→v3 全迁移），CRUD / 寻径 / 锚点移动 /
//! 流转守卫逐项核。

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::pedantic
)]

use forge_db::open_database;
use forge_spec::errors::SpecErrorCode;
use forge_spec::machines::ObjectiveStatus;
use forge_spec::milestone::{
    AcEntryInput, CreateMilestoneInput, MilestoneService, MoveMilestoneInput,
    TransitionMilestoneInput, UpdateMilestoneInput,
};
use forge_spec::roadmap::{CreateRoadmapInput, RoadmapService};
use forge_spec::specs::TransitionActor;

const KEY: &str = "Z-project-demo@deadbeef";

/// 常数时间戳（每次调用 +N 秒区分台账行序）。
fn ts_at(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_768_000_000 + seconds, 0).expect("常数时间戳构造失败")
}

/// 测试骨架：临时文件库（v1→v3 全迁移）。
struct Harness {
    _dir: tempfile::TempDir,
    conn: rusqlite::Connection,
}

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
        Self { _dir: dir, conn }
    }

    fn service(&self) -> MilestoneService<'_> {
        MilestoneService::new(&self.conn)
    }

    fn roadmap_service(&self) -> RoadmapService<'_> {
        RoadmapService::new(&self.conn)
    }

    fn create_roadmap(&self, slug: &str) -> forge_spec::repos::RoadmapRow {
        self.roadmap_service()
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: KEY.to_owned(),
                    slug: slug.to_owned(),
                    title: "演示路线图".to_owned(),
                    brief: None,
                    ac_entries: Some(vec![
                        AcEntryInput {
                            id: Some("rm-ac-1".to_owned()),
                            criterion: "路线图级判据".to_owned(),
                            address: None,
                        }
                        .into_roadmap_input(),
                    ]),
                },
                ts_at(0),
            )
            .expect("create roadmap")
    }

    fn create_milestone(&self, roadmap_id: &str, title: &str) -> forge_spec::repos::MilestoneRow {
        self.service()
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap_id.to_owned(),
                    title: title.to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                ts_at(10),
            )
            .expect("create milestone")
    }

    fn count(&self, sql: &str) -> i64 {
        self.conn
            .query_row(sql, [], |r| r.get::<_, i64>(0))
            .expect("count")
    }
}

/// roadmap 侧 AC 条目无 address——milestone 入参类型与 roadmap 入参类型互转桥。
trait IntoRoadmapAcInput {
    fn into_roadmap_input(self) -> forge_spec::roadmap::AcEntryInput;
}

impl IntoRoadmapAcInput for AcEntryInput {
    fn into_roadmap_input(self) -> forge_spec::roadmap::AcEntryInput {
        forge_spec::roadmap::AcEntryInput {
            id: self.id,
            criterion: self.criterion,
            address: None,
        }
    }
}

#[test]
fn milestone_can_be_created_with_seq_max_plus_one() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let first = h.create_milestone(&roadmap.id, "里程碑一");
    assert_eq!(first.seq, 1);
    assert_eq!(first.status, ObjectiveStatus::InProgress);
    let second = h.create_milestone(&roadmap.id, "里程碑二");
    assert_eq!(second.seq, 2);
    assert_eq!(second.status, ObjectiveStatus::Pending);
}

#[test]
fn milestone_create_rejects_unknown_roadmap() {
    let h = Harness::new();
    let err = h
        .service()
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: "nope".to_owned(),
                title: "x".to_owned(),
                brief: None,
                ac_entries: None,
            },
            ts_at(0),
        )
        .expect_err("缺席 roadmap 必拒");
    assert_eq!(err.code, SpecErrorCode::RoadmapUnknown);
}

#[test]
fn milestone_create_validates_ac_address_targets() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    // 合法指向：address 落在父 roadmap AC id 集内。
    let ok = h
        .service()
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "里程碑".to_owned(),
                brief: None,
                ac_entries: Some(vec![AcEntryInput {
                    id: None,
                    criterion: "里程碑级判据".to_owned(),
                    address: Some("rm-ac-1".to_owned()),
                }]),
            },
            ts_at(0),
        )
        .expect("合法 address 放行");
    assert_eq!(ok.ac_json.len(), 1);
    assert_eq!(ok.ac_json[0].address.as_deref(), Some("rm-ac-1"));
    // 指向缺席：address 不在父 roadmap AC id 集内即拒。
    let err = h
        .service()
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "里程碑".to_owned(),
                brief: None,
                ac_entries: Some(vec![AcEntryInput {
                    id: None,
                    criterion: "里程碑级判据".to_owned(),
                    address: Some("rm-ac-404".to_owned()),
                }]),
            },
            ts_at(1),
        )
        .expect_err("缺席指向必拒");
    assert_eq!(err.code, SpecErrorCode::AcInvalid);
    // 结构非法：重复 id 即拒。
    let err = h
        .service()
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "里程碑".to_owned(),
                brief: None,
                ac_entries: Some(vec![
                    AcEntryInput {
                        id: Some("dup".to_owned()),
                        criterion: "a".to_owned(),
                        address: None,
                    },
                    AcEntryInput {
                        id: Some("dup".to_owned()),
                        criterion: "b".to_owned(),
                        address: None,
                    },
                ]),
            },
            ts_at(2),
        )
        .expect_err("重复 id 必拒");
    assert_eq!(err.code, SpecErrorCode::AcInvalid);
}

#[test]
fn milestone_can_be_updated() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let m = h.create_milestone(&roadmap.id, "旧标题");
    let updated = h
        .service()
        .update_milestone(
            &UpdateMilestoneInput {
                milestone_id: m.id.clone(),
                title: Some("新标题".to_owned()),
                brief: Some("新简报".to_owned()),
                ac_entries: None,
            },
            ts_at(20),
        )
        .expect("update milestone");
    assert_eq!(updated.title, "新标题");
    assert_eq!(updated.brief.as_deref(), Some("新简报"));
    // ac_entries 缺席 = 不动：seq 与状态保持。
    assert_eq!(updated.seq, 1);
    assert_eq!(updated.status, ObjectiveStatus::InProgress);
}

#[test]
fn milestone_update_rejects_unknown_id() {
    let h = Harness::new();
    let err = h
        .service()
        .update_milestone(
            &UpdateMilestoneInput {
                milestone_id: "nope".to_owned(),
                title: Some("x".to_owned()),
                brief: None,
                ac_entries: None,
            },
            ts_at(0),
        )
        .expect_err("缺席 milestone 必拒");
    assert_eq!(err.code, SpecErrorCode::MilestoneUnknown);
}

#[test]
fn milestone_can_move_before_and_after_anchor() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let b = h.create_milestone(&roadmap.id, "乙");
    let c = h.create_milestone(&roadmap.id, "丙");
    // after 乙 → 甲乙丙（丙移到乙后，即原位）。
    let result = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: c.id.clone(),
                before: None,
                after: Some(b.id.clone()),
            },
            ts_at(40),
        )
        .expect("move after");
    assert_eq!(result.assignments.len(), 3);
    assert_eq!(result.started_writes.len(), 0);
    // before 甲 → 丙甲乙：丙挪到队首（前序零 → 视为前序全 completed，但丙已开工，hold）。
    let result = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: c.id.clone(),
                before: Some(a.id.clone()),
                after: None,
            },
            ts_at(50),
        )
        .expect("move before");
    let titles: Vec<(String, i64)> = h
        .service()
        .list_milestones(&roadmap.id)
        .expect("list")
        .into_iter()
        .map(|m| (m.title, m.seq))
        .collect();
    assert_eq!(
        titles,
        vec![
            ("丙".to_owned(), 1),
            ("甲".to_owned(), 2),
            ("乙".to_owned(), 3),
        ]
    );
    assert!(result.assignments.contains(&(c.id.clone(), 1)));
}

#[test]
fn move_reorder_rejudges_pending_starts() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let _b = h.create_milestone(&roadmap.id, "乙");
    // 甲流转 completed（乙前序全 completed → 乙开工），随后把甲挪回乙后 → 乙回 pending
    // 不可能（completed 不可流转），改为验证：新 pending 的丙挪到队首时同事务开工。
    h.service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: a.id.clone(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(20),
        )
        .expect("accept 甲");
    h.service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: a.id.clone(),
                to: ObjectiveStatus::Completed,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(21),
        )
        .expect("complete 甲");
    assert_eq!(
        h.service()
            .get_milestone(KEY, "demo", 2)
            .expect("query")
            .expect("乙存在")
            .status,
        ObjectiveStatus::InProgress
    );
    let c = h.create_milestone(&roadmap.id, "丙");
    assert_eq!(c.status, ObjectiveStatus::Pending);
    // 把丙挪到 seq 首位 → 前序零视为全 completed → 同事务开工。
    let result = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: c.id.clone(),
                before: Some(a.id.clone()),
                after: None,
            },
            ts_at(60),
        )
        .expect("move 丙 before 甲");
    assert_eq!(result.started_writes.len(), 1);
    assert_eq!(result.started_writes[0].entity_kind, "milestone");
    let fresh = h
        .service()
        .get_milestone(KEY, "demo", 1)
        .expect("query")
        .expect("丙存在");
    assert_eq!(fresh.id, c.id);
    assert_eq!(fresh.status, ObjectiveStatus::InProgress);
}

#[test]
fn move_rejects_invalid_anchors() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let b = h.create_milestone(&roadmap.id, "乙");
    // 双锚即拒。
    let err = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: b.id.clone(),
                before: Some(a.id.clone()),
                after: Some(a.id.clone()),
            },
            ts_at(0),
        )
        .expect_err("双锚必拒");
    assert_eq!(err.code, SpecErrorCode::NotFound);
    // 零锚即拒。
    let err = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: b.id.clone(),
                before: None,
                after: None,
            },
            ts_at(0),
        )
        .expect_err("零锚必拒");
    assert_eq!(err.code, SpecErrorCode::NotFound);
    // 锚为自身即拒。
    let err = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: b.id.clone(),
                before: None,
                after: Some(b.id.clone()),
            },
            ts_at(0),
        )
        .expect_err("锚为自身必拒");
    assert_eq!(err.code, SpecErrorCode::NotFound);
    // 锚缺席于该 roadmap 即拒。
    let other = h.create_roadmap("other");
    let err = h
        .service()
        .move_milestone(
            &MoveMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                milestone_id: b.id.clone(),
                before: None,
                after: Some(other.id.clone()),
            },
            ts_at(0),
        )
        .expect_err("锚缺席必拒");
    assert_eq!(err.code, SpecErrorCode::MilestoneUnknown);
}

#[test]
fn milestone_can_transition_and_rejects_illegal_or_unnoted_edges() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    h.create_milestone(&roadmap.id, "首位");
    let pending = h.create_milestone(&roadmap.id, "待开始");
    // 非法边：pending → awaiting_acceptance 即拒。
    let err = h
        .service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: pending.id.clone(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(0),
        )
        .expect_err("非法边必拒");
    assert_eq!(err.code, SpecErrorCode::IllegalTransition);
    // 合法边：pending → in_progress（台账两行：milestone 自身 + roadmap 开工）。
    let (fresh, _) = h
        .service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: pending.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(1),
        )
        .expect("流转 in_progress");
    assert_eq!(fresh.status, ObjectiveStatus::InProgress);
    // 退回边缺理由即拒。
    h.service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: pending.id.clone(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(2),
        )
        .expect("流转 awaiting_acceptance");
    let err = h
        .service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: pending.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(3),
        )
        .expect_err("缺理由必拒");
    assert_eq!(err.code, SpecErrorCode::RejectNoteRequired);
    let (fresh, _) = h
        .service()
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: pending.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: Some("验收不过".to_owned()),
                actor: TransitionActor::Ui,
            },
            ts_at(4),
        )
        .expect("退回附理由放行");
    assert_eq!(fresh.status, ObjectiveStatus::InProgress);
}

#[test]
fn milestone_can_be_queried_by_roadmap_slug_and_seq_and_listed() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let b = h.create_milestone(&roadmap.id, "乙");
    // 寻径命中。
    let hit = h
        .service()
        .get_milestone(KEY, "demo", 2)
        .expect("query")
        .expect("命中");
    assert_eq!(hit.id, b.id);
    // 缺席 seq / 缺席 roadmap 返回 None。
    assert!(
        h.service()
            .get_milestone(KEY, "demo", 9)
            .expect("q")
            .is_none()
    );
    assert!(
        h.service()
            .get_milestone(KEY, "none", 1)
            .expect("q")
            .is_none()
    );
    // 列出 = seq 序全链。
    let listed = h.service().list_milestones(&roadmap.id).expect("list");
    assert_eq!(
        listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec![a.id.as_str(), b.id.as_str()]
    );
    assert_eq!(h.count("SELECT COUNT(*) FROM spec_milestones"), 2);
}
