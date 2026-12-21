//! 规格详情读面装配（architecture §2）：本模块是唯一 import forge-dispatch
//! 读面类型的装配点——`spec_detail_card` 一次调用 → 页面视图模型；KPI 计数与
//! 任务集共用同一份缓存，KPI 只是过滤投影，不重读库。

use std::collections::HashSet;

use forge_dispatch::studio_read::{SpecDetailCard, SpecDetailInput, TaskCard};

use crate::studio_read::{ReadDiagSink, SharedReader, report_degraded};

/// 读面装配失败（typed 码 + 明细）：页面渲染「读取失败，请重试」兜底态，
/// 与空数据可区分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailLoadFailure {
    pub code: &'static str,
    pub detail: String,
}

/// KPI 筛选格：任务总数 = `None`（全部任务投影），四格各对应一种过滤。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KpiKind {
    Done,
    Running,
    Blocked,
    AcMet,
}

impl KpiKind {
    /// KPI 格标签（ui-usage §3：任务总数 / 已完成 / 执行中 / 阻塞 / AC 达标）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Done => "已完成",
            Self::Running => "执行中",
            Self::Blocked => "阻塞",
            Self::AcMet => "AC 达标",
        }
    }
}

/// 规格详情读面装配：`spec_detail_card` 一次调用。失败带 typed 码上抛。
pub fn load_spec_detail(
    reader: &SharedReader,
    slug: &str,
    sink: &ReadDiagSink,
) -> Result<SpecDetailCard, DetailLoadFailure> {
    reader
        .spec_detail_card(&SpecDetailInput {
            slug: slug.to_owned(),
        })
        .map_err(|error| {
            report_degraded(
                sink,
                "load_spec_detail",
                slug,
                error.code(),
                &error.to_string(),
            );
            DetailLoadFailure {
                code: error.code(),
                detail: error.to_string(),
            }
        })
}

/// 页头出处行：`slug · 路线图 › 里程碑`；独立 Spec 只有 slug。
#[must_use]
pub fn origin_line(head: &forge_dispatch::studio_read::SpecDetailHead) -> String {
    match (&head.roadmap_slug, &head.milestone_title) {
        (Some(roadmap), Some(milestone)) => format!("{} · {} › {}", head.slug, roadmap, milestone),
        _ => head.slug.clone(),
    }
}

/// 命中「达标 AC」的任务标识集：AC 状态 = 全部命中任务最新结算的聚合（读面已算），
/// 本投影只按 `status == "met"` 收集命中任务，不重读库。
#[must_use]
fn met_task_ids(card: &SpecDetailCard) -> HashSet<String> {
    card.goals
        .iter()
        .flat_map(|goal| &goal.acs)
        .filter(|ac| ac.status == "met")
        .flat_map(|ac| ac.tasks.iter().map(|task| task.task_id.clone()))
        .collect()
}

/// KPI 过滤投影：同一份任务缓存上的过滤（None = 全部任务），不重读库。
#[must_use]
pub fn filtered_tasks(filter: Option<KpiKind>, card: &SpecDetailCard) -> Vec<TaskCard> {
    match filter {
        None => card.tasks.clone(),
        Some(kind) => {
            let met = if kind == KpiKind::AcMet {
                met_task_ids(card)
            } else {
                HashSet::new()
            };
            card.tasks
                .iter()
                .filter(|task| match kind {
                    KpiKind::Done => task.status == "completed",
                    KpiKind::Running => task.status == "in_progress",
                    KpiKind::Blocked => task.status == "blocked",
                    KpiKind::AcMet => met.contains(&task.id),
                })
                .cloned()
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use forge_dispatch::studio_read::{
        AcEvidence, CheckpointMetrics, DocRef, GoalNode, Inspector, SpecDetailHead, SpecKpi,
    };

    use super::*;

    fn task(id: &str, status: &str) -> TaskCard {
        TaskCard {
            id: id.to_owned(),
            slug: "sd".to_owned(),
            local_id: id.to_owned(),
            title: format!("任务 {id}"),
            status: status.to_owned(),
            expert: None,
            deps: Vec::new(),
            waiting_on_me: Vec::new(),
        }
    }

    fn ac(id: &str, status: &str, task_ids: &[&str]) -> AcEvidence {
        AcEvidence {
            id: id.to_owned(),
            text: format!("判据 {id}"),
            status: status.to_owned(),
            tasks: task_ids
                .iter()
                .map(|task_id| forge_dispatch::studio_read::AcTaskRef {
                    task_id: (*task_id).to_owned(),
                    commit: None,
                    gate: None,
                    artifacts: Vec::new(),
                    debt: None,
                    settlement_seq: 0,
                })
                .collect(),
        }
    }

    fn fixture(
        tasks: &[TaskCard],
        acs: &[AcEvidence],
        roadmap: Option<&str>,
        milestone: Option<&str>,
    ) -> SpecDetailCard {
        SpecDetailCard {
            head: SpecDetailHead {
                slug: "sd".to_owned(),
                title: "夹具规格".to_owned(),
                roadmap_slug: roadmap.map(str::to_owned),
                milestone_title: milestone.map(str::to_owned),
                status: "awaiting_acceptance".to_owned(),
                tiers: Vec::new(),
            },
            kpi: SpecKpi {
                tasks_total: tasks.len() as u64,
                tasks_done: tasks.iter().filter(|t| t.status == "completed").count() as u64,
                in_progress: tasks.iter().filter(|t| t.status == "in_progress").count() as u64,
                blocked: tasks.iter().filter(|t| t.status == "blocked").count() as u64,
                ac_met: acs.iter().filter(|ac| ac.status == "met").count() as u64,
                ac_total: acs.len() as u64,
            },
            goals: vec![GoalNode {
                id: "g1".to_owned(),
                title: "G1".to_owned(),
                acs: acs.to_vec(),
            }],
            tasks: tasks.to_vec(),
            bugs: Vec::new(),
            history: Vec::new(),
            inspector: Inspector {
                checkpoints: CheckpointMetrics {
                    total: 0,
                    completed: 0,
                    snapshots: None,
                },
                docs: Vec::<DocRef>::new(),
            },
        }
    }

    #[test]
    fn origin_line_uses_slug_only_for_standalone_spec() {
        let card = fixture(&[], &[], None, None);
        assert_eq!(origin_line(&card.head), "sd");
    }

    #[test]
    fn origin_line_joins_roadmap_and_milestone() {
        let card = fixture(&[], &[], Some("rm"), Some("ms"));
        assert_eq!(origin_line(&card.head), "sd · rm › ms");
    }

    #[test]
    fn filtered_tasks_none_projects_whole_cache() {
        let card = fixture(
            &[task("a", "completed"), task("b", "blocked")],
            &[],
            Some("rm"),
            Some("ms"),
        );
        assert_eq!(filtered_tasks(None, &card).len(), 2);
    }

    #[test]
    fn filtered_tasks_status_kinds_filter_without_reread() {
        let card = fixture(
            &[
                task("a", "completed"),
                task("b", "in_progress"),
                task("c", "blocked"),
            ],
            &[],
            None,
            None,
        );
        assert_eq!(
            filtered_tasks(Some(KpiKind::Done), &card)
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a"]
        );
        assert_eq!(
            filtered_tasks(Some(KpiKind::Running), &card)
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["b"]
        );
        assert_eq!(
            filtered_tasks(Some(KpiKind::Blocked), &card)
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["c"]
        );
    }

    #[test]
    fn filtered_tasks_ac_met_projects_tasks_of_met_acs() {
        let card = fixture(
            &[task("a", "completed"), task("b", "in_progress")],
            &[ac("1", "met", &["a"]), ac("2", "unmet", &["b"])],
            None,
            None,
        );
        assert_eq!(
            filtered_tasks(Some(KpiKind::AcMet), &card)
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a"]
        );
    }
}
