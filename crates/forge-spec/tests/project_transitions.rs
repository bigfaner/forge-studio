#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::sync::{Arc, Mutex};

use chrono::DateTime;
use forge_db::open_database;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::milestone::{CreateMilestoneInput, TransitionMilestoneInput};
use forge_spec::roadmap::{CreateRoadmapInput, TransitionRoadmapInput};
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

const KEY: &str = "Z-project-demo@deadbeef";
const OTHER_KEY: &str = "Z-project-other@cafebabe";

const NOW: DateTime<chrono::Utc> = match DateTime::from_timestamp(1_768_000_000, 0) {
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

fn ts_at(seconds: i64) -> DateTime<chrono::Utc> {
    NOW + chrono::Duration::seconds(seconds)
}

struct Harness {
    _dir: tempfile::TempDir,
    writer: FsDocWriter,
    service: SpecService,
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
        let service = SpecService::from_shared(Arc::new(Mutex::new(conn)));
        let writer = FsDocWriter {
            project_root: dir.path().to_path_buf(),
        };
        Self {
            _dir: dir,
            writer,
            service,
        }
    }

    fn seed_three_entities(&self) {
        let roadmap = self
            .service
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: KEY.to_owned(),
                    slug: "roadmap-a".to_owned(),
                    title: "路线图甲".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                ts_at(1),
            )
            .expect("create roadmap");
        let milestone = self
            .service
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap.id.clone(),
                    title: "里程碑甲".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                ts_at(2),
            )
            .expect("create milestone");
        let spec = self
            .service
            .create_spec(
                &CreateSpecInput {
                    project_key: KEY.to_owned(),
                    slug: "spec-a".to_owned(),
                    title: "规格甲".to_owned(),
                    tiers: Some(vec!["internal-api".to_owned()]),
                    goals: vec![GoalInput {
                        title: "目标一".to_owned(),
                        brief: None,
                        acs: vec!["判据 A".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &self.writer,
                ts_at(3),
            )
            .expect("create spec");

        for (sec, to) in [
            (4, SpecStatus::AwaitingApproval),
            (5, SpecStatus::Approved),
            (6, SpecStatus::InProgress),
            (7, SpecStatus::AwaitingAcceptance),
        ] {
            self.service
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: KEY.to_owned(),
                        slug: spec.slug.clone(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &self.writer,
                    ts_at(sec),
                )
                .expect("spec transition");
        }
        self.service
            .transition_milestone(
                &TransitionMilestoneInput {
                    milestone_id: milestone.id.clone(),
                    to: ObjectiveStatus::AwaitingAcceptance,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                ts_at(8),
            )
            .expect("milestone transition");
        self.service
            .transition_roadmap(
                &TransitionRoadmapInput {
                    roadmap_id: roadmap.id.clone(),
                    to: ObjectiveStatus::AwaitingAcceptance,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                ts_at(9),
            )
            .expect("roadmap transition");
    }

    fn seed_other_project_spec(&self) {
        let spec = self
            .service
            .create_spec(
                &CreateSpecInput {
                    project_key: OTHER_KEY.to_owned(),
                    slug: "spec-other".to_owned(),
                    title: "规格乙".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "目标乙".to_owned(),
                        brief: None,
                        acs: vec!["判据乙".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &self.writer,
                ts_at(50),
            )
            .expect("create other spec");
        self.service
            .transition_spec(
                &TransitionSpecInput {
                    project_key: OTHER_KEY.to_owned(),
                    slug: spec.slug.clone(),
                    to: SpecStatus::AwaitingApproval,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &self.writer,
                ts_at(51),
            )
            .expect("other awaiting approval");
        self.service
            .transition_spec(
                &TransitionSpecInput {
                    project_key: OTHER_KEY.to_owned(),
                    slug: spec.slug.clone(),
                    to: SpecStatus::Approved,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &self.writer,
                ts_at(52),
            )
            .expect("other approved");
        self.service
            .transition_spec(
                &TransitionSpecInput {
                    project_key: OTHER_KEY.to_owned(),
                    slug: spec.slug.clone(),
                    to: SpecStatus::InProgress,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &self.writer,
                ts_at(53),
            )
            .expect("other in progress");
        self.service
            .transition_spec(
                &TransitionSpecInput {
                    project_key: OTHER_KEY.to_owned(),
                    slug: spec.slug,
                    to: SpecStatus::AwaitingAcceptance,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &self.writer,
                ts_at(54),
            )
            .expect("other awaiting");
    }

    fn all_transitions(&self) -> Vec<forge_spec::service::ProjectTransitionRow> {
        self.service
            .list_project_transitions(KEY, 0, 1000)
            .expect("list transitions")
    }
}

#[test]
fn merges_three_entities_in_desc_order() {
    let h = Harness::new();
    h.seed_three_entities();
    h.seed_other_project_spec();

    let rows = h.all_transitions();
    assert_eq!(
        rows.len(),
        8,
        "显式流转 4+1+1 条 + create_milestone 隐式开工 2 条"
    );
    for row in &rows {
        assert_ne!(row.entity_kind, "goal");
        assert!(
            [
                "draft",
                "awaiting_approval",
                "approved",
                "in_progress",
                "pending"
            ]
            .contains(&row.from_status.as_str()),
            "from_status 取值在状态词表内"
        );
    }
    let titles: std::collections::HashSet<&str> = rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        ["规格甲", "里程碑甲", "路线图甲"].into_iter().collect(),
        "每行带本实体标题"
    );
    assert_eq!(rows[0].entity_kind, "roadmap");
    assert_eq!(rows[0].to_status, "awaiting_acceptance");
    assert_eq!(rows[1].entity_kind, "milestone");
    let kinds: Vec<&str> = rows.iter().map(|r| r.entity_kind.as_str()).collect();
    assert_eq!(
        kinds[..6],
        ["roadmap", "milestone", "spec", "spec", "spec", "spec"]
    );
    let tail_kinds: std::collections::HashSet<&str> = kinds[6..].iter().copied().collect();
    assert_eq!(tail_kinds, ["milestone", "roadmap"].into_iter().collect());
    assert!(
        rows[6..]
            .iter()
            .all(|r| r.from_status == "pending" && r.to_status == "in_progress"),
        "隐式开工行 pending → in_progress"
    );
}

#[test]
fn transitions_pagination_covers_without_overlap() {
    let h = Harness::new();
    h.seed_three_entities();

    let full = h.all_transitions();
    assert_eq!(full.len(), 8);

    let mut paged = Vec::new();
    let mut offset = 0u64;
    loop {
        let page = h
            .service
            .list_project_transitions(KEY, offset, 3)
            .expect("page");
        let page_len = page.len();
        paged.extend(page);
        if page_len < 3 {
            break;
        }
        offset += 3;
    }
    assert_eq!(paged, full, "分页拼接 == 全量：不重不漏");

    let beyond = h
        .service
        .list_project_transitions(KEY, 100, 10)
        .expect("beyond");
    assert_eq!(beyond.len(), 0, "offset 超界 → 空页");
}

#[test]
fn transitions_tiebreak_same_second_stable_desc() {
    let h = Harness::new();
    h.seed_three_entities();

    // 再造两条同秒流转：milestone 甲退回 in_progress（note 必填）再进 awaiting_acceptance。
    let roadmap_id = h.service.list_roadmaps(KEY).expect("roadmaps")[0]
        .id
        .clone();
    let milestone = h
        .service
        .list_milestones(&roadmap_id)
        .expect("milestones")
        .into_iter()
        .next()
        .expect("milestone");
    h.service
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: Some("退回返工".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            ts_at(20),
        )
        .expect("milestone rollback");
    h.service
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone.id.clone(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(20),
        )
        .expect("milestone re-accept");

    let rows = h.all_transitions();
    assert_eq!(rows.len(), 10);
    // 隐式开工对（同秒）落在时间线末尾：同秒并列按 rowid（插入序）倒序，稳定可复现，
    // 不再依赖 UUID 字典序碰运气。
    // 隐式开工对（同秒）落在时间线末尾：同秒并列按 rowid（插入序）排序，
    // 两次读取序一致——不再依赖 UUID 字典序碰运气。
    let tail = &rows[8..];
    assert_eq!(tail[0].created_at, tail[1].created_at, "同秒两条都入面");
    assert_eq!(tail[0].to_status, "in_progress");
    assert_eq!(tail[1].to_status, "in_progress");
    assert_eq!(h.all_transitions(), rows, "同秒并列排序稳定可复现");

    let page0 = h.service.list_project_transitions(KEY, 8, 1).expect("p0");
    let page1 = h.service.list_project_transitions(KEY, 9, 1).expect("p1");
    assert_eq!(page0[0].id, tail[0].id);
    assert_eq!(page1[0].id, tail[1].id);
}

#[test]
fn awaiting_acceptance_covers_three_entities_only() {
    let h = Harness::new();
    h.seed_three_entities();

    let items = h.service.list_awaiting_acceptance(KEY).expect("awaiting");
    let mut kinds: Vec<&str> = items.iter().map(|i| i.kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["milestone", "roadmap", "spec"]);
    let titles: std::collections::HashSet<&str> = items.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(
        titles,
        ["规格甲", "里程碑甲", "路线图甲"].into_iter().collect(),
        "三实体待验收各一"
    );
    let created_by_kind: std::collections::HashMap<&str, DateTime<chrono::Utc>> = items
        .iter()
        .map(|i| {
            (
                i.kind,
                DateTime::parse_from_rfc3339(&i.created_at)
                    .expect("created_at 为 RFC3339 时间串")
                    .with_timezone(&chrono::Utc),
            )
        })
        .collect();
    assert_eq!(created_by_kind.get("roadmap"), Some(&ts_at(1)));
    assert_eq!(created_by_kind.get("milestone"), Some(&ts_at(2)));
    assert_eq!(created_by_kind.get("spec"), Some(&ts_at(3)));

    // 流转出 awaiting_acceptance 后即离集合（milestone 退回需 note）。
    let roadmap_id = h.service.list_roadmaps(KEY).expect("roadmaps")[0]
        .id
        .clone();
    h.service
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id,
                to: ObjectiveStatus::InProgress,
                note: Some("验收退回".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            ts_at(30),
        )
        .expect("roadmap rollback");
    let mut kinds_after: Vec<&str> = h
        .service
        .list_awaiting_acceptance(KEY)
        .expect("awaiting after")
        .into_iter()
        .map(|i| i.kind)
        .collect();
    kinds_after.sort_unstable();
    assert_eq!(kinds_after, ["milestone", "spec"]);

    // 其他项目待验收不入本项目集合。
    h.seed_other_project_spec();
    let mut kinds_final: Vec<&str> = h
        .service
        .list_awaiting_acceptance(KEY)
        .expect("awaiting final")
        .into_iter()
        .map(|i| i.kind)
        .collect();
    kinds_final.sort_unstable();
    assert_eq!(kinds_final, ["milestone", "spec"]);

    let empty = h
        .service
        .list_awaiting_acceptance("Z-project-none@0000")
        .expect("empty");
    assert_eq!(empty.len(), 0, "无数据项目 → 空集合（非错误）");
}

#[test]
fn transitions_empty_project_returns_empty_page() {
    let h = Harness::new();
    let rows = h
        .service
        .list_project_transitions("Z-project-none@0000", 0, 10)
        .expect("empty transitions");
    assert_eq!(rows.len(), 0);
}
