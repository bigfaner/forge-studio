//! 左树读面装配（studio-shell-common 5.1）：门面 `project_tree` 一次调用 → `TreeRailModel`。
//! 过渡直查（逐级内核调用 + 同连接 AC 聚合）已删除；折叠与「每批 5 个」归 TreeRailState。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use forge_dispatch::studio_read::{ProjectTree, ProjectTreeInput, ReadError, SpecCardsInput};

use crate::common::wire::{
    MilestoneNode, RoadmapNode, SpecNode, TreeRailModel, TreeRowKey, TreeStatus,
};
use crate::pages::{NavTarget, SpecView};
use crate::studio_read::{ReadDiagSink, SharedReader, report_degraded};

/// 共享库路径（与 forge-compose `open_forge_db` 同一落点）。
#[must_use]
pub fn forge_db_path(forge_root: &Path) -> PathBuf {
    forge_root.join("db").join("forge").join("forge.db")
}

/// 内核状态原文 → 左树状态点。
#[must_use]
pub fn status_of(status: &str) -> TreeStatus {
    match status {
        "awaiting_approval" | "awaiting_acceptance" => TreeStatus::Waiting,
        "in_progress" => TreeStatus::Running,
        "completed" => TreeStatus::Completed,
        _ => TreeStatus::Neutral,
    }
}

/// 行键 → 导航目标：树内只上抛，不直接挂页。
#[must_use]
pub fn nav_target(key: &TreeRowKey) -> Option<NavTarget> {
    match key {
        TreeRowKey::Overview => Some(NavTarget::Overview),
        TreeRowKey::Ledger => Some(NavTarget::Ledger),
        TreeRowKey::Roadmap(slug) => Some(NavTarget::Roadmap { slug: slug.clone() }),
        TreeRowKey::Milestone { roadmap, id } => Some(NavTarget::Milestone {
            roadmap: roadmap.clone(),
            id: id.clone(),
        }),
        TreeRowKey::Spec { slug, .. } => Some(NavTarget::SpecDetail {
            slug: slug.clone(),
            view: SpecView::AcLink,
        }),
    }
}

/// 读面单一入口：失败不再吞错，返回 `Result` 由页面层折叠成 `read_failed` 标记
/// （空数据与读失败在模型上可分），失败分支经 sink 记结构化诊断。
pub fn load_tree_rail(
    reader: &SharedReader,
    project_key: &str,
    sink: &ReadDiagSink,
) -> Result<TreeRailModel, ReadError> {
    let input = ProjectTreeInput {
        project_key: project_key.to_owned(),
    };
    match reader.project_tree(&input) {
        Ok(tree) => {
            let titles = load_spec_titles(reader, project_key, tree.spec_total);
            Ok(model_of(&tree, &titles))
        }
        Err(error) => {
            report_degraded(
                sink,
                "load_tree_rail",
                project_key,
                error.code(),
                &error.to_string(),
            );
            Err(error)
        }
    }
}

fn load_spec_titles(
    reader: &SharedReader,
    project_key: &str,
    spec_total: u64,
) -> HashMap<String, String> {
    let mut titles = HashMap::new();
    if spec_total == 0 {
        return titles;
    }
    let mut offset = 0u64;
    let page_size = 200u64;
    while offset < spec_total {
        let Ok(page) = reader.spec_cards(&SpecCardsInput {
            project_key: project_key.to_owned(),
            milestone_id: None,
            offset,
            limit: page_size,
        }) else {
            break;
        };
        if page.rows.is_empty() {
            break;
        }
        let fetched = u64::try_from(page.rows.len()).unwrap_or(page_size);
        for card in page.rows {
            titles.insert(card.slug, card.title);
        }
        offset += fetched;
        if fetched < page_size {
            break;
        }
    }
    titles
}

/// `ProjectTree` → 左树模型：挂载期与概览 KPI 共用同一份 `project_tree` 结果。
#[must_use]
pub fn tree_rail_model_of(tree: &ProjectTree) -> TreeRailModel {
    model_of(tree, &HashMap::new())
}

fn model_of(tree: &ProjectTree, spec_titles: &HashMap<String, String>) -> TreeRailModel {
    let mut roadmaps = Vec::with_capacity(tree.roadmaps.len());
    for roadmap in &tree.roadmaps {
        let milestones = roadmap
            .milestones
            .iter()
            .map(|milestone| MilestoneNode {
                id: milestone.id.clone(),
                seq: milestone.seq,
                title: milestone.title.clone(),
                status: status_of(&milestone.status),
                specs: milestone
                    .specs
                    .iter()
                    .map(|spec| spec_node_of(spec, spec_titles))
                    .collect(),
            })
            .collect();
        roadmaps.push(RoadmapNode {
            slug: roadmap.slug.clone(),
            title: roadmap.title.clone(),
            status: status_of(&roadmap.status),
            milestones,
        });
    }
    let standalone: Vec<SpecNode> = tree
        .standalone_specs
        .iter()
        .map(|spec| spec_node_of(spec, spec_titles))
        .collect();
    TreeRailModel {
        read_failed: false,
        overview_pending: tree.pending_count,
        overview_specs: tree.spec_total,
        ledger_open: tree.open_bug_count,
        ledger_total: tree.bug_total,
        roadmaps,
        standalone,
    }
}

fn spec_node_of(
    spec: &forge_dispatch::studio_read::SpecNode,
    spec_titles: &HashMap<String, String>,
) -> SpecNode {
    SpecNode {
        slug: spec.slug.clone(),
        title: spec_titles.get(&spec.slug).cloned().unwrap_or_default(),
        status: status_of(&spec.status),
        ac_done: spec.ac_done,
        ac_total: spec.ac_total,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::Utc;
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_project::service::{BugService, RecordBugInput, SessionContext};
    use forge_spec::doc_writer::FsDocWriter;
    use forge_spec::machines::SpecStatus;
    use forge_spec::milestone::CreateMilestoneInput;
    use forge_spec::roadmap::CreateRoadmapInput;
    use forge_spec::service::SpecService;
    use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

    use super::*;
    use crate::studio_read::{production_reader, stderr_diag_sink};

    struct TestClock;
    impl Clock for TestClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    /// 步进时钟：每次取时 +1 分钟，保证夹具行 `(created_at, id)` 排序可判定。
    struct SteppedClock(std::sync::atomic::AtomicI64);
    impl Clock for SteppedClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            let step = self.0.fetch_add(60, std::sync::atomic::Ordering::Relaxed);
            Utc::now() + chrono::Duration::seconds(step)
        }
    }

    struct FailRunner;
    impl CommandRunner for FailRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "test runner never runs".to_owned(),
                timed_out: false,
            })
        }
    }

    fn spec_with_acs(slug: &str, milestone: Option<&str>) -> CreateSpecInput {
        CreateSpecInput {
            project_key: "proj-a".to_owned(),
            slug: slug.to_owned(),
            title: format!("夹具 {slug}"),
            tiers: None,
            goals: vec![GoalInput {
                title: "G".to_owned(),
                brief: None,
                acs: vec!["AC 一".to_owned(), "AC 二".to_owned(), "AC 三".to_owned()],
            }],
            doc_rel_path: None,
            doc_content: None,
            milestone_id: milestone.map(str::to_owned),
        }
    }

    /// 临时库夹具：2 Roadmap / 里程碑 / Spec（含独立 Spec）经生产写径构造。
    fn fixture(root: &Path) {
        let clock = SteppedClock(std::sync::atomic::AtomicI64::new(0));
        let conn = forge_compose::open_forge_db(root, &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: root.join("project"),
        };
        let rm_a = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: "proj-a".to_owned(),
                    slug: "roadmap-a".to_owned(),
                    title: "路线图甲".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock.now(),
            )
            .expect("建 roadmap-a");
        let rm_b = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: "proj-a".to_owned(),
                    slug: "roadmap-b".to_owned(),
                    title: "路线图乙".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock.now(),
            )
            .expect("建 roadmap-b");
        let ms_a = specs
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: rm_a.id.clone(),
                    title: "里程碑甲一".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock.now(),
            )
            .expect("建里程碑");
        specs
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: rm_b.id,
                    title: "里程碑乙一".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                clock.now(),
            )
            .expect("建里程碑乙一");
        for (slug, milestone) in [
            ("spec-linked-a", Some(ms_a.id.as_str())),
            ("spec-linked-b", Some(ms_a.id.as_str())),
            ("spec-standalone", None),
        ] {
            specs
                .create_spec(&spec_with_acs(slug, milestone), &writer, clock.now())
                .expect("建 spec");
        }
    }

    fn reader_of(root: &Path) -> SharedReader {
        production_reader(root)
    }

    #[test]
    fn tree_structure_reflects_roadmap_milestone_spec_chain() {
        let root = tempfile::tempdir().expect("临时根");
        fixture(root.path());

        let model = load_tree_rail(&reader_of(root.path()), "proj-a", stderr_diag_sink())
            .expect("读树成功");
        assert_eq!(model.roadmaps.len(), 2, "两条 roadmap 三级树");
        let roadmap_a = model
            .roadmaps
            .iter()
            .find(|roadmap| roadmap.slug == "roadmap-a")
            .expect("roadmap-a 节点");
        let roadmap_b = model
            .roadmaps
            .iter()
            .find(|roadmap| roadmap.slug == "roadmap-b")
            .expect("roadmap-b 节点");
        assert_eq!(roadmap_a.milestones.len(), 1);
        assert_eq!(
            roadmap_a.milestones[0]
                .specs
                .iter()
                .map(|spec| spec.slug.as_str())
                .collect::<Vec<_>>(),
            vec!["spec-linked-b", "spec-linked-a"],
            "同秩按 created_at DESC 固定排序（b 后建在前）"
        );
        assert_eq!(roadmap_b.milestones.len(), 1);
        assert_eq!(model.standalone.len(), 1);
        assert_eq!(model.standalone[0].slug, "spec-standalone");
        assert_eq!(model.overview_specs, 3);
        assert_eq!(model.overview_pending, 0, "草稿不计待裁决");
        assert_eq!(model.ledger_total, 0);
    }

    #[test]
    fn ac_counts_and_status_mapping_flow_into_nodes() {
        let root = tempfile::tempdir().expect("临时根");
        fixture(root.path());
        let conn = forge_compose::open_forge_db(root.path(), &TestClock).expect("开库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "spec-linked-a".to_owned(),
                    to: SpecStatus::AwaitingApproval,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                TestClock.now(),
            )
            .expect("流转 spec");

        let model = load_tree_rail(&reader_of(root.path()), "proj-a", stderr_diag_sink())
            .expect("读树成功");
        let ms = &model
            .roadmaps
            .iter()
            .find(|roadmap| roadmap.slug == "roadmap-a")
            .expect("roadmap-a 节点")
            .milestones[0];
        assert_eq!(ms.ac_total(), 6, "两挂链 spec 各 3 条 AC");
        assert_eq!(ms.ac_done(), 0, "无达标 AC");
        assert_eq!(ms.specs[0].slug, "spec-linked-a", "待评审秩 0 排前");
        assert_eq!(ms.specs[0].status, TreeStatus::Waiting);
        assert_eq!(ms.specs[1].status, TreeStatus::Neutral);
        assert_eq!(model.overview_pending, 1);
    }

    fn seed_project_row(root: &Path, key: &str) {
        forge_compose::open_forge_db(root, &TestClock)
            .expect("开库")
            .lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, '夹具项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [key],
            )
            .expect("预置项目行");
    }

    #[test]
    fn bug_counts_flow_into_ledger_zone() {
        let root = tempfile::tempdir().expect("临时根");
        fixture(root.path());
        seed_project_row(root.path(), "proj-a");
        let conn = forge_compose::open_forge_db(root.path(), &TestClock).expect("开库");
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &RecordBugInput {
                project_key: "proj-a".to_owned(),
                summary: "开放缺陷".to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: None,
                recurrence_of: None,
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记 bug");

        let model = load_tree_rail(&reader_of(root.path()), "proj-a", stderr_diag_sink())
            .expect("读树成功");
        assert_eq!(model.ledger_open, 1);
        assert_eq!(model.ledger_total, 1);
    }

    #[test]
    fn empty_database_yields_default_model() {
        let root = tempfile::tempdir().expect("临时根");
        forge_compose::open_forge_db(root.path(), &TestClock).expect("建库");
        let model = load_tree_rail(&reader_of(root.path()), "proj-a", stderr_diag_sink())
            .expect("空库是合法读面");
        assert_eq!(model, TreeRailModel::default());
    }

    #[test]
    fn missing_database_yields_read_failure() {
        let root = tempfile::tempdir().expect("临时根");
        let model = load_tree_rail(
            &reader_of(&root.path().join("none")),
            "proj-a",
            stderr_diag_sink(),
        );
        let error = model.expect_err("库缺失不再吞错为默认模型");
        assert_eq!(
            error.code(),
            "ERR_STUDIO_READ_INPUT_INVALID",
            "库缺失应折叠为 typed 读失败错误码（fail-closed）"
        );
    }
}
