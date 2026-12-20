//! 左树读面装配（studio-shell-common 5.1）：内核行 → `TreeRailModel`。
//!
//! 过渡口径：读模型 `project_tree` 未落地，本模块逐级调用内核服务面
//! （`list_roadmaps` / `list_milestones` / `list_milestone_specs` / `list_specs`）
//! 后整块替换；`list_specs` 无 AC 汇总字段，AC 计数经同连接的 goals/ACs
//! 聚合查询补齐（done = 已完成 goal 名下的 AC 条数）。Bug 计数经 forge-project。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use forge_infra::ports::{SystemClock, SystemRunner};
use forge_mcp::db::open_forge_db;
use forge_project::repos::BugStatus;
use forge_project::service::{BugService, BugStatsInput};
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::repos::SpecRow;
use forge_spec::service::SpecService;

use crate::common::wire::{MilestoneNode, RoadmapNode, SpecNode, TreeRailModel, TreeStatus};

/// 内核状态 → 左树状态点与排序秩映射（秩映射本卡提供）。
#[must_use]
pub fn spec_status(status: SpecStatus) -> TreeStatus {
    match status {
        SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance => TreeStatus::Waiting,
        SpecStatus::InProgress => TreeStatus::Running,
        SpecStatus::Completed => TreeStatus::Completed,
        // 已批准视同待开始，草稿 / 已废弃中性灰。
        SpecStatus::Draft | SpecStatus::Approved | SpecStatus::Discarded => TreeStatus::Neutral,
    }
}

#[must_use]
pub fn objective_status(status: ObjectiveStatus) -> TreeStatus {
    match status {
        ObjectiveStatus::AwaitingAcceptance => TreeStatus::Waiting,
        ObjectiveStatus::InProgress => TreeStatus::Running,
        ObjectiveStatus::Pending => TreeStatus::Neutral,
        ObjectiveStatus::Completed => TreeStatus::Completed,
    }
}

/// 读面单一入口：任一分项读失败按默认值收敛（左树只装饰，不阻断首屏）。
#[must_use]
pub fn load_tree_rail(forge_root: &Path, project_key: &str) -> TreeRailModel {
    let mut model = TreeRailModel::default();
    let Some(conn) = open_forge_db(forge_root, &SystemClock).ok() else {
        return model;
    };
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let ac_counts = spec_ac_counts(&specs, project_key);
    fill_spec_zones(&specs, &mut model, project_key, &ac_counts);
    fill_roadmap_zone(&specs, &mut model, project_key, &ac_counts);
    let bugs = BugService::from_parts(
        Arc::clone(&conn),
        Arc::new(SystemRunner),
        Arc::new(SystemClock),
    );
    if let Ok(stats) = bugs.bug_stats(&BugStatsInput {
        project_key,
        status: &[],
        search: None,
        error_types: &[],
        recurrence_only: None,
    }) {
        model.ledger_total = stats.by_status.values().sum();
        model.ledger_open = stats.by_status.get(&BugStatus::Open).copied().unwrap_or(0);
    }
    model
}

/// 第一 / 三区：概览计数行与独立 Spec 清单。
fn fill_spec_zones(
    specs: &SpecService,
    model: &mut TreeRailModel,
    project_key: &str,
    ac_counts: &HashMap<String, (u64, u64)>,
) {
    let Ok(rows) = specs.list_specs(project_key, None) else {
        return;
    };
    model.overview_specs = rows.len() as u64;
    model.overview_pending = rows
        .iter()
        .filter(|row| {
            matches!(
                row.status,
                SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance
            )
        })
        .count() as u64;
    model.standalone = rows
        .iter()
        .filter(|row| row.milestone_id.is_none())
        .map(|row| spec_node(row, ac_counts))
        .collect();
}

/// 第二区：Roadmap → 里程碑 → Spec 三级树。
fn fill_roadmap_zone(
    specs: &SpecService,
    model: &mut TreeRailModel,
    project_key: &str,
    ac_counts: &HashMap<String, (u64, u64)>,
) {
    if let Ok(roadmaps) = specs.list_roadmaps(project_key) {
        model.roadmaps = roadmaps
            .iter()
            .filter_map(|roadmap| roadmap_node(specs, roadmap, ac_counts))
            .collect();
    }
}

fn roadmap_node(
    specs: &SpecService,
    row: &forge_spec::repos::RoadmapRow,
    ac_counts: &HashMap<String, (u64, u64)>,
) -> Option<RoadmapNode> {
    let milestones = specs.list_milestones(&row.id).ok()?;
    let mut nodes = Vec::new();
    for milestone in milestones {
        let milestone_specs = specs.list_milestone_specs(&milestone.id).ok()?;
        nodes.push(MilestoneNode {
            id: milestone.id.clone(),
            seq: milestone.seq,
            title: milestone.title.clone(),
            status: objective_status(milestone.status),
            specs: milestone_specs
                .iter()
                .map(|spec| spec_node(spec, ac_counts))
                .collect(),
        });
    }
    Some(RoadmapNode {
        slug: row.slug.clone(),
        status: objective_status(row.status),
        milestones: nodes,
    })
}

fn spec_node(row: &SpecRow, ac_counts: &HashMap<String, (u64, u64)>) -> SpecNode {
    let (ac_done, ac_total) = ac_counts.get(&row.id).copied().unwrap_or((0, 0));
    SpecNode {
        slug: row.slug.clone(),
        status: spec_status(row.status),
        ac_done,
        ac_total,
    }
}

/// 同连接聚合查询：每 spec 的（AC 总数，已完成 goal 名下 AC 数）。
/// `list_specs` 无 AC 汇总字段（设计 §7 数据缺口），落地后整块替换。
fn spec_ac_counts(specs: &SpecService, project_key: &str) -> HashMap<String, (u64, u64)> {
    let conn = specs.shared_conn();
    let Ok(guard) = conn.lock() else {
        return HashMap::new();
    };
    let Ok(mut statement) = guard.prepare(
        "SELECT s.id,
            (SELECT COUNT(*) FROM spec_goals g JOIN spec_acs a ON a.goal_id = g.id
              WHERE g.spec_id = s.id) AS ac_total,
            (SELECT COUNT(*) FROM spec_goals g JOIN spec_acs a ON a.goal_id = g.id
              WHERE g.spec_id = s.id AND g.goal_status = 'completed') AS ac_done
         FROM spec_specs s WHERE s.project_key = ?1",
    ) else {
        return HashMap::new();
    };
    statement
        .query_map([project_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                ),
            ))
        })
        .map_or_else(
            |_| HashMap::new(),
            |rows| rows.filter_map(Result::ok).collect(),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::Utc;
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_spec::doc_writer::FsDocWriter;
    use forge_spec::milestone::CreateMilestoneInput;
    use forge_spec::roadmap::CreateRoadmapInput;
    use forge_spec::service::SpecService;
    use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

    use super::*;

    struct TestClock;
    impl Clock for TestClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    struct FailRunner;
    impl CommandRunner for FailRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "test runner never runs".to_owned(),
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
        let conn = open_forge_db(root, &TestClock).expect("建库");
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
                TestClock.now(),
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
                TestClock.now(),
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
                TestClock.now(),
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
                TestClock.now(),
            )
            .expect("建里程碑乙一");

        specs
            .create_spec(
                &spec_with_acs("spec-linked-a", Some(&ms_a.id)),
                &writer,
                TestClock.now(),
            )
            .expect("建挂链 spec");
        specs
            .create_spec(
                &spec_with_acs("spec-linked-b", Some(&ms_a.id)),
                &writer,
                TestClock.now(),
            )
            .expect("建挂链 spec");
        specs
            .create_spec(
                &spec_with_acs("spec-standalone", None),
                &writer,
                TestClock.now(),
            )
            .expect("建独立 spec");
    }

    #[test]
    fn tree_structure_reflects_roadmap_milestone_spec_chain() {
        let root = tempfile::tempdir().expect("临时根");
        fixture(root.path());

        let model = load_tree_rail(root.path(), "proj-a");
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
            vec!["spec-linked-a", "spec-linked-b"],
            "里程碑下挂其归属 specs"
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
        let conn = open_forge_db(root.path(), &TestClock).expect("开库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        // spec-linked-a 流转到待评审（琥珀、秩 0），spec-linked-b 保持草稿。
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

        let model = load_tree_rail(root.path(), "proj-a");
        let ms = &model
            .roadmaps
            .iter()
            .find(|roadmap| roadmap.slug == "roadmap-a")
            .expect("roadmap-a 节点")
            .milestones[0];
        assert_eq!(ms.ac_total(), 6, "两挂链 spec 各 3 条 AC");
        assert_eq!(ms.ac_done(), 0, "无已完成 goal");
        assert_eq!(ms.specs[0].slug, "spec-linked-a", "待评审秩 0 排前");
        assert_eq!(ms.specs[0].status, TreeStatus::Waiting);
        assert_eq!(ms.specs[1].status, TreeStatus::Neutral);
        assert_eq!(model.overview_pending, 1);
    }

    fn seed_project_row(root: &Path, key: &str) {
        open_forge_db(root, &TestClock)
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
        let conn = open_forge_db(root.path(), &TestClock).expect("开库");
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &forge_project::service::RecordBugInput {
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
            &forge_project::service::SessionContext::default(),
        )
        .expect("记 bug");

        let model = load_tree_rail(root.path(), "proj-a");
        assert_eq!(model.ledger_open, 1);
        assert_eq!(model.ledger_total, 1);
    }

    #[test]
    fn empty_database_yields_default_model() {
        let root = tempfile::tempdir().expect("临时根");
        open_forge_db(root.path(), &TestClock).expect("建库");
        let model = load_tree_rail(root.path(), "proj-a");
        assert_eq!(model, TreeRailModel::default());
    }

    #[test]
    fn missing_database_yields_default_model() {
        let root = tempfile::tempdir().expect("临时根");
        let model = load_tree_rail(&root.path().join("none"), "proj-a");
        assert_eq!(model, TreeRailModel::default());
    }
}
