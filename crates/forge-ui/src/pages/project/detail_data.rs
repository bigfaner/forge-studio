//! 规格详情读面装配（architecture §2）：本模块是唯一 import forge-dispatch
//! 读面类型的装配点——`spec_detail_card` 一次调用 → 页面视图模型；KPI 计数与
//! 任务集共用同一份缓存，KPI 只是过滤投影，不重读库。

use std::collections::{HashMap, HashSet};

use forge_dispatch::studio_read::{SpecDetailCard, SpecDetailInput, TaskCard};

use crate::common::highlight::{EdgeStatus, Kinship, NodeId};
use crate::common::widgets::PillVariant;
use crate::common::wire::{WireEdge, WireModel, WireNode};
use crate::pages::SpecView;
use crate::studio_read::{ReadDiagSink, SharedReader, report_degraded};

/// 读面装配失败（typed 码 + 明细）：页面渲染「读取失败，请重试」兜底态，
/// 与空数据可区分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailLoadFailure {
    pub code: &'static str,
    pub detail: String,
}

/// KPI 筛选格：任务总数 = `None`（全部任务投影），四格各对应一种过滤。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KpiKind {
    Done,
    Running,
    Blocked,
    AcMet,
}

impl KpiKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::common::labels::task_status_label;
        match self {
            Self::Done => task_status_label("completed").label,
            Self::Running => task_status_label("in_progress").label,
            Self::Blocked => task_status_label("blocked").label,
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

/// 泳道四列投影（ui-usage §3.4）：列序 0 待办 / 1 进行中 / 2 阻塞与中断 / 3 已完成；
/// pending 归待办，其余状态（suspended / skipped 等）也归待办。
#[must_use]
pub fn swimlane_columns(tasks: &[TaskCard]) -> [Vec<TaskCard>; 4] {
    let mut lanes: [Vec<TaskCard>; 4] = Default::default();
    for task in tasks {
        let lane = match task.status.as_str() {
            "in_progress" => 1,
            "blocked" | "interrupted" => 2,
            "completed" => 3,
            _ => 0,
        };
        lanes[lane].push(task.clone());
    }
    lanes
}

/// AC 连线读面模型（ui-usage §3.1）：左列 AC 节点、右列任务节点、边 AC → 任务
/// 一条 AC 可引出多条；Kinship 父链按 AC 编号建（兄弟 = 同 AC 其它任务）。
#[derive(Clone, Debug, Default)]
pub struct AcLinkWire {
    pub model: WireModel,
    pub kin: Kinship,
    /// 任务节点 NodeId → 任务标识：节点点击写任务详情弹窗目标。
    pub task_ids: HashMap<NodeId, String>,
}

/// AC 显示代号（ui-usage §3.1 `AC-x.y` 等宽）：x = Goal 序、y = AC 序（1 起）。
/// 读面 `AcEvidence.id` 是内核随机 id，不用于显示。
#[must_use]
fn ac_code(goal_index: usize, ac_index: usize) -> String {
    format!("AC-{}.{}", goal_index + 1, ac_index + 1)
}

/// AC 状态 pill：达标绿、其余中性灰（染色规则：只染完成与「等你」，红只给失败）。
#[must_use]
fn ac_pill(status: &str) -> (PillVariant, String) {
    let label = crate::common::labels::ac_status_label(status);
    (label.variant, label.label.to_owned())
}

/// 任务状态 pill：词表中文 + completed 绿、blocked 红、其余中性。
#[must_use]
fn task_pill(status: &str) -> (PillVariant, String) {
    let label = crate::common::labels::task_status_label(status);
    (label.variant, label.label.to_owned())
}

/// 边染色来源状态：AC 达标按已完成染上游，其余按等待染。
#[must_use]
fn ac_edge_status(status: &str) -> EdgeStatus {
    if status == "met" {
        EdgeStatus::Completed
    } else {
        EdgeStatus::Other
    }
}

/// 任务节点元信息行 `专家 · 提交`：缺项略去，双缺不渲染；提交哈希取前
/// 8 位短码，卡片次行不落全文哈希（长 hex 降为次要信息，ui-shape §0.2）。
#[must_use]
fn task_meta(expert: Option<&str>, commit: Option<&str>) -> Option<String> {
    let commit = commit
        .filter(|commit| !commit.is_empty())
        .map(|commit| commit.chars().take(8).collect::<String>());
    match (expert, commit) {
        (Some(expert), Some(commit)) => Some(format!("{expert} · {commit}")),
        (Some(expert), None) => Some(expert.to_owned()),
        (None, Some(commit)) => Some(commit),
        (None, None) => None,
    }
}

/// AC 连线装配：AC 节点在前（goals → acs 序），任务节点在后（`tasks` 投影序）；
/// 一条 AC 对每个命中任务一条边（任务不在投影内的边不画）；任务的 Kinship
/// 父 = 首个命中它的 AC。`tasks` 传 KPI 过滤后的任务集即得筛选态连线面。
#[must_use]
pub fn ac_link_wire(card: &SpecDetailCard, tasks: &[TaskCard]) -> AcLinkWire {
    let mut next_id: NodeId = 0;
    let mut model = WireModel::default();
    let mut kin_map = HashMap::new();
    let mut task_ids = HashMap::new();
    let mut commit_by_task: HashMap<&str, &str> = HashMap::new();
    let mut ac_node_ids: Vec<NodeId> = Vec::new();

    for (goal_index, goal) in card.goals.iter().enumerate() {
        for (ac_index, ac) in goal.acs.iter().enumerate() {
            next_id += 1;
            ac_node_ids.push(next_id);
            model.nodes.push(WireNode::ac(
                next_id,
                ac_code(goal_index, ac_index),
                Some(ac_pill(&ac.status)),
                ac.text.clone(),
            ));
            for reference in &ac.tasks {
                commit_by_task
                    .entry(reference.task_id.as_str())
                    .or_insert(reference.commit.as_deref().unwrap_or(""));
            }
        }
    }
    let ac_count = next_id;

    let node_id_of_task: HashMap<String, NodeId> = tasks
        .iter()
        .enumerate()
        .map(|(index, task)| (task.id.clone(), ac_count + index as u64 + 1))
        .collect();
    for task in tasks {
        let Some(&node) = node_id_of_task.get(&task.id) else {
            continue;
        };
        let commit = commit_by_task
            .get(task.id.as_str())
            .copied()
            .filter(|commit| !commit.is_empty());
        let meta = task_meta(task.expert.as_deref(), commit);
        model.nodes.push(WireNode::task(
            node,
            task.local_id.clone(),
            Some(task_pill(&task.status)),
            task.title.clone(),
            meta,
        ));
        task_ids.insert(node, task.id.clone());
    }

    for (ac_index, ac) in card
        .goals
        .iter()
        .flat_map(|goal| goal.acs.iter())
        .enumerate()
    {
        let Some(&from) = ac_node_ids.get(ac_index) else {
            continue;
        };
        let mut seen = HashSet::new();
        for reference in &ac.tasks {
            if !seen.insert(reference.task_id.clone()) {
                continue;
            }
            let Some(&to) = node_id_of_task.get(&reference.task_id) else {
                continue;
            };
            kin_map.entry(to).or_insert(from);
            model.edges.push(WireEdge {
                from,
                to,
                from_status: ac_edge_status(&ac.status),
            });
        }
    }

    AcLinkWire {
        model,
        kin: Kinship::new(kin_map.into_iter().collect()),
        task_ids,
    }
}

/// DAG 读面模型（ui-usage §3.3）：节点 = 任务卡（id + 状态 pill / 标题 /
/// 专家 · 提交），边 = 前置（`TaskCard.deps`）→ 后继。
#[derive(Clone, Debug, Default)]
pub struct DagWire {
    pub model: WireModel,
    /// 任务节点 NodeId → 任务标识：节点点击写任务详情弹窗目标。
    pub task_ids: HashMap<NodeId, String>,
}

/// 边染色来源状态：completed 绿 / blocked 红 / 其它灰。
#[must_use]
fn task_edge_status(status: &str) -> EdgeStatus {
    match status {
        "completed" => EdgeStatus::Completed,
        "blocked" => EdgeStatus::Blocked,
        _ => EdgeStatus::Other,
    }
}

/// DAG 装配：任务节点按读面 rank 序编号；前置不在本 spec 任务集内的边跳过。
#[must_use]
pub fn dag_task_wire(card: &SpecDetailCard) -> DagWire {
    dag_task_wire_for(card, &card.tasks)
}

#[must_use]
pub fn dag_task_wire_for(card: &SpecDetailCard, tasks: &[TaskCard]) -> DagWire {
    let mut commit_by_task: HashMap<&str, &str> = HashMap::new();
    for reference in card
        .goals
        .iter()
        .flat_map(|goal| &goal.acs)
        .flat_map(|ac| &ac.tasks)
    {
        commit_by_task
            .entry(reference.task_id.as_str())
            .or_insert(reference.commit.as_deref().unwrap_or(""));
    }
    let node_of_task: HashMap<&str, NodeId> = tasks
        .iter()
        .enumerate()
        .map(|(index, task)| (task.id.as_str(), index as NodeId + 1))
        .collect();
    let mut model = WireModel::default();
    let mut task_ids = HashMap::new();
    for task in tasks {
        let Some(&node) = node_of_task.get(task.id.as_str()) else {
            continue;
        };
        let commit = commit_by_task
            .get(task.id.as_str())
            .copied()
            .filter(|commit| !commit.is_empty());
        let meta = task_meta(task.expert.as_deref(), commit);
        model.nodes.push(WireNode::task(
            node,
            task.local_id.clone(),
            Some(task_pill(&task.status)),
            task.title.clone(),
            meta,
        ));
        task_ids.insert(node, task.id.clone());
    }
    let mut seen_edges = HashSet::new();
    for task in tasks {
        let Some(&to) = node_of_task.get(task.id.as_str()) else {
            continue;
        };
        for dep in &task.deps {
            let Some(&from) = node_of_task.get(dep.as_str()) else {
                continue;
            };
            if !seen_edges.insert((from, to)) {
                continue;
            }
            let from_status = tasks
                .iter()
                .find(|pre| pre.id == *dep)
                .map_or(EdgeStatus::Other, |pre| task_edge_status(&pre.status));
            model.edges.push(WireEdge {
                from,
                to,
                from_status,
            });
        }
    }
    DagWire { model, task_ids }
}

/// (view, kpi_filter) 键下的视图投影：过滤任务集、泳道四列、DAG 与 AC 连线读面模型。
#[derive(Clone, Debug)]
pub struct ViewProjection {
    pub tasks: Vec<TaskCard>,
    pub swimlane: [Vec<TaskCard>; 4],
    pub dag: DagWire,
    pub aclink: AcLinkWire,
}

/// 投影记忆（architecture §3）：按 (view, kpi_filter) 记忆已算结果——切视图 /
/// 切 KPI 回到已算组合不重算过滤投影、泳道四列与 DAG 装配；页面实例独占，
/// 无淘汰（重读详情卡时 `clear`）。
#[derive(Debug, Default)]
pub struct ProjectionCache {
    entries: HashMap<(SpecView, Option<KpiKind>), ViewProjection>,
    computes: usize,
}

impl ProjectionCache {
    /// 累计计算次数（走查断言「同键二次取用计算次数 0」的读数）。
    #[must_use]
    pub fn computes(&self) -> usize {
        self.computes
    }

    /// 取键下的投影：未算过才算一次并计数，算过直接返回缓存。
    pub fn get(
        &mut self,
        view: SpecView,
        kpi: Option<KpiKind>,
        card: &SpecDetailCard,
    ) -> &ViewProjection {
        let key = (view, kpi);
        match self.entries.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let tasks = filtered_tasks(kpi, card);
                let swimlane = swimlane_columns(&tasks);
                let dag = dag_task_wire_for(card, &tasks);
                let aclink = ac_link_wire(card, &tasks);
                self.computes += 1;
                slot.insert(ViewProjection {
                    tasks,
                    swimlane,
                    dag,
                    aclink,
                })
            }
        }
    }

    /// 详情卡重读后整表失效（写径回流走 reload）。
    pub fn clear(&mut self) {
        self.entries.clear();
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
                    evidence: None,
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

    #[test]
    fn swimlane_columns_bucket_by_status_with_rest_in_todo() {
        let cards = vec![
            task("a", "pending"),
            task("b", "in_progress"),
            task("c", "blocked"),
            task("d", "completed"),
            task("e", "skipped"),
            task("f", "interrupted"),
        ];
        let lanes = swimlane_columns(&cards);
        let labels: [Vec<&str>; 4] = lanes
            .iter()
            .map(|lane| lane.iter().map(|t| t.id.as_str()).collect())
            .collect::<Vec<_>>()
            .try_into()
            .expect("四列");
        assert_eq!(
            labels,
            [vec!["a", "e"], vec!["b"], vec!["c", "f"], vec!["d"]],
            "pending 与其余状态归待办、interrupted 归阻塞列，四列各按状态聚合"
        );
    }

    mod projection_cache {
        use super::super::{ProjectionCache, SpecView};
        use super::{KpiKind, fixture, task};

        fn card_with_mixed_statuses() -> forge_dispatch::studio_read::SpecDetailCard {
            fixture(
                &[
                    task("a", "completed"),
                    task("b", "in_progress"),
                    task("c", "blocked"),
                ],
                &[],
                None,
                None,
            )
        }

        fn ids(projection: &super::super::ViewProjection) -> Vec<&str> {
            projection
                .tasks
                .iter()
                .map(|task| task.id.as_str())
                .collect()
        }

        #[test]
        fn same_key_second_get_recomputes_nothing() {
            let card = card_with_mixed_statuses();
            let mut cache = ProjectionCache::default();
            let first = cache.get(SpecView::Dag, None, &card).clone();
            assert_eq!(cache.computes(), 1, "首算计一次");
            let second = cache.get(SpecView::Dag, None, &card).clone();
            assert_eq!(cache.computes(), 1, "同键二次取用计算次数 0");
            assert_eq!(ids(&first), ids(&second), "投影未变");
        }

        #[test]
        fn view_round_trip_hits_cache_for_computed_key() {
            let card = card_with_mixed_statuses();
            let mut cache = ProjectionCache::default();
            cache.get(SpecView::AcLink, None, &card);
            cache.get(SpecView::AcLink, Some(KpiKind::Done), &card);
            cache.get(SpecView::Dag, Some(KpiKind::Done), &card);
            assert_eq!(cache.computes(), 3, "三个组合各算一次");
            let done = cache
                .get(SpecView::AcLink, Some(KpiKind::Done), &card)
                .clone();
            assert_eq!(cache.computes(), 3, "切回已算组合不重算");
            assert_eq!(ids(&done), vec!["a"], "过滤投影保持 Done 口径");
        }

        #[test]
        fn cache_carry_projection_parts_per_key() {
            let card = card_with_mixed_statuses();
            let mut cache = ProjectionCache::default();
            let projection = cache.get(SpecView::Swimlane, None, &card);
            assert_eq!(
                projection.swimlane.iter().map(Vec::len).collect::<Vec<_>>(),
                vec![0, 1, 1, 1],
                "泳道列随投影缓存（执行中 / 阻塞 / 已完成各一）"
            );
            assert_eq!(projection.dag.model.nodes.len(), 3, "DAG 装配随投影缓存");
        }

        #[test]
        fn clear_forces_recompute() {
            let card = card_with_mixed_statuses();
            let mut cache = ProjectionCache::default();
            cache.get(SpecView::AcLink, None, &card);
            cache.clear();
            cache.get(SpecView::AcLink, None, &card);
            assert_eq!(cache.computes(), 2, "重读详情卡后整表失效重算");
        }
    }

    mod ac_link {
        use forge_dispatch::studio_read::{AcTaskRef, GoalNode, SpecDetailCard, TaskCard};

        use super::super::{AcLinkWire, KpiKind, ac_link_wire, filtered_tasks};
        use super::{fixture, task};
        use crate::common::highlight::{EdgeClass, EdgeKey, EdgeStatus, NodeClass, highlight};
        use crate::common::widgets::PillVariant;
        use crate::common::wire::WireNodeKind;

        fn expert_task(id: &str, status: &str, expert: Option<&str>) -> TaskCard {
            TaskCard {
                expert: expert.map(str::to_owned),
                ..task(id, status)
            }
        }

        fn ref_of(task_id: &str, commit: Option<&str>) -> AcTaskRef {
            AcTaskRef {
                task_id: task_id.to_owned(),
                commit: commit.map(str::to_owned),
                gate: None,
                artifacts: Vec::new(),
                debt: None,
                evidence: None,
                settlement_seq: 0,
            }
        }

        fn aclink_card() -> SpecDetailCard {
            let mut card = fixture(
                &[
                    expert_task("a", "completed", Some("ui-craftsman")),
                    expert_task("b", "in_progress", Some("ui-craftsman")),
                    expert_task("c", "blocked", None),
                ],
                &[],
                None,
                None,
            );
            card.goals = vec![
                GoalNode {
                    id: "g1".to_owned(),
                    title: "G1".to_owned(),
                    acs: vec![forge_dispatch::studio_read::AcEvidence {
                        id: "AC-1.1".to_owned(),
                        text: "判据 1.1".to_owned(),
                        status: "met".to_owned(),
                        tasks: vec![ref_of("a", Some("fx-commit-a")), ref_of("b", None)],
                    }],
                },
                GoalNode {
                    id: "g2".to_owned(),
                    title: "G2".to_owned(),
                    acs: vec![forge_dispatch::studio_read::AcEvidence {
                        id: "AC-2.1".to_owned(),
                        text: "判据 2.1".to_owned(),
                        status: "unmet".to_owned(),
                        tasks: vec![ref_of("c", Some("fx-commit-c"))],
                    }],
                },
            ];
            card
        }

        #[test]
        fn ac_nodes_lead_and_task_nodes_follow_with_pills() {
            let card = aclink_card();
            let wire = ac_link_wire(&card, &card.tasks);
            let kinds: Vec<_> = wire
                .model
                .nodes
                .iter()
                .map(|node| (node.kind, node.label.clone()))
                .collect();
            assert_eq!(
                kinds,
                vec![
                    (WireNodeKind::Ac, "AC-1.1".to_owned()),
                    (WireNodeKind::Ac, "AC-2.1".to_owned()),
                    (WireNodeKind::Task, "a".to_owned()),
                    (WireNodeKind::Task, "b".to_owned()),
                    (WireNodeKind::Task, "c".to_owned()),
                ]
            );
            let ac = &wire.model.nodes[0];
            assert_eq!(
                ac.pill,
                Some((PillVariant::Green, "已达成".to_owned())),
                "达标 AC 状态 pill 绿 + 词表值"
            );
            let unmet = &wire.model.nodes[1];
            assert_eq!(
                unmet.pill,
                Some((PillVariant::Gray, "未达成".to_owned())),
                "未达标 AC pill 中性灰 + 词表值"
            );
            let done = &wire.model.nodes[2];
            assert_eq!(
                done.pill,
                Some((PillVariant::Green, "已完成".to_owned())),
                "completed 任务 pill 绿 + 词表值"
            );
            let running = &wire.model.nodes[3];
            assert_eq!(
                running.pill,
                Some((PillVariant::Gray, "进行中".to_owned())),
                "in_progress 任务 pill 中性 + 词表值"
            );
            let blocked = &wire.model.nodes[4];
            assert_eq!(
                blocked.pill,
                Some((PillVariant::Red, "阻塞".to_owned())),
                "blocked 任务 pill 红 + 词表值"
            );
        }

        #[test]
        fn one_ac_draws_multiple_edges_colored_by_ac_status() {
            let card = aclink_card();
            let wire = ac_link_wire(&card, &card.tasks);
            let edges: Vec<_> = wire
                .model
                .edges
                .iter()
                .map(|edge| (edge.from, edge.to, edge.from_status))
                .collect();
            assert_eq!(
                edges,
                vec![
                    (1, 3, EdgeStatus::Completed),
                    (1, 4, EdgeStatus::Completed),
                    (2, 5, EdgeStatus::Other),
                ],
                "AC-1.1 一条引出多条线；边色按 AC 状态"
            );
        }

        #[test]
        fn hovering_task_lights_same_ac_sibling_only() {
            let card = aclink_card();
            let AcLinkWire { model, kin, .. } = ac_link_wire(&card, &card.tasks);
            let edges: Vec<crate::common::highlight::Edge> = model
                .edges
                .iter()
                .map(|edge| crate::common::highlight::Edge {
                    from: edge.from,
                    to: edge.to,
                    from_status: edge.from_status,
                })
                .collect();
            let out = highlight(&edges, Some(4), &kin);
            assert_eq!(out.node_state[&3], NodeClass::Hl, "同 AC 兄弟任务 a 同亮");
            assert_eq!(
                out.node_state[&1],
                NodeClass::HlPass,
                "父 AC 节点按来源状态染绿"
            );
            assert_eq!(out.node_state[&5], NodeClass::Dim, "异 AC 任务 dim");
            assert_eq!(
                out.edge_class[&EdgeKey { from: 1, to: 3 }],
                EdgeClass::Sibling,
                "兄弟边 Sibling 类"
            );
        }

        #[test]
        fn task_meta_joins_expert_and_commit_omitting_missing() {
            let card = aclink_card();
            let wire = ac_link_wire(&card, &card.tasks);
            let sub = |label: &str| {
                wire.model
                    .nodes
                    .iter()
                    .find(|node| node.label == label)
                    .and_then(|node| node.sub.clone())
            };
            assert_eq!(sub("a").as_deref(), Some("ui-craftsman · fx-commi"));
            assert_eq!(sub("b").as_deref(), Some("ui-craftsman"));
            assert_eq!(sub("c").as_deref(), Some("fx-commi"), "无专家只留提交短码");
        }

        #[test]
        fn task_meta_never_carries_full_commit_hash() {
            let hex = "0123456789abcdef0123456789abcdef01234567";
            assert_eq!(
                super::task_meta(Some("ui-craftsman"), Some(hex)).as_deref(),
                Some("ui-craftsman · 01234567"),
                "卡片次行不落 40 位十六进制全文"
            );
            assert_eq!(
                super::task_meta(None, Some(hex)).as_deref(),
                Some("01234567")
            );
            assert_eq!(
                super::task_meta(Some("ui-craftsman"), Some("")).as_deref(),
                Some("ui-craftsman")
            );
            assert_eq!(super::task_meta(None, None), None);
        }

        #[test]
        fn task_ids_map_nodes_to_task_id_for_dialog_target() {
            let card = aclink_card();
            let wire = ac_link_wire(&card, &card.tasks);
            assert_eq!(wire.task_ids.get(&3).map(String::as_str), Some("a"));
            assert_eq!(wire.task_ids.get(&1), None, "AC 节点不进任务映射");
        }

        #[test]
        fn filtered_task_set_limits_task_nodes_and_edges() {
            let card = aclink_card();
            let blocked = filtered_tasks(Some(KpiKind::Blocked), &card);
            let wire = ac_link_wire(&card, &blocked);
            let labels: Vec<&str> = wire
                .model
                .nodes
                .iter()
                .map(|node| node.label.as_str())
                .collect();
            assert_eq!(
                labels,
                vec!["AC-1.1", "AC-2.1", "c"],
                "筛选后任务列只剩所选状态任务，AC 列保持全量"
            );
            assert_eq!(
                wire.model
                    .edges
                    .iter()
                    .map(|edge| (edge.from, edge.to))
                    .collect::<Vec<_>>(),
                vec![(2, 3)],
                "只画 AC → 投影内任务的连线"
            );
            assert_eq!(wire.task_ids.get(&3).map(String::as_str), Some("c"));
        }
    }

    mod dag_wire {
        use super::super::{DagWire, dag_task_wire};
        use super::{fixture, task};
        use crate::common::wire::WireNodeKind;
        use forge_dispatch::studio_read::TaskCard;

        fn dep_task(id: &str, status: &str, deps: &[&str]) -> TaskCard {
            TaskCard {
                deps: deps.iter().map(|dep| (*dep).to_owned()).collect(),
                ..task(id, status)
            }
        }

        fn diamond_card() -> Vec<TaskCard> {
            vec![
                dep_task("a", "completed", &[]),
                dep_task("b", "completed", &["a"]),
                dep_task("c", "blocked", &["a"]),
                dep_task("d", "in_progress", &["a", "b"]),
                dep_task("e", "blocked", &["c"]),
            ]
        }

        #[test]
        fn dag_nodes_are_task_cards_with_pills_and_dialog_ids() {
            let DagWire { model, task_ids } =
                dag_task_wire(&fixture(&diamond_card(), &[], None, None));
            assert!(
                model
                    .nodes
                    .iter()
                    .all(|node| node.kind == WireNodeKind::Task),
                "DAG 节点全部任务型"
            );
            assert_eq!(model.nodes[2].label, "c");
            assert_eq!(task_ids.get(&1).map(String::as_str), Some("a"));
            assert_eq!(task_ids.get(&4).map(String::as_str), Some("d"));
        }

        #[test]
        fn dag_edges_follow_deps_colored_by_predecessor_status() {
            let DagWire { model, .. } = dag_task_wire(&fixture(&diamond_card(), &[], None, None));
            let edges: Vec<_> = model
                .edges
                .iter()
                .map(|edge| (edge.from, edge.to, edge.from_status))
                .collect();
            assert_eq!(
                edges,
                vec![
                    (1, 2, crate::common::highlight::EdgeStatus::Completed),
                    (1, 3, crate::common::highlight::EdgeStatus::Completed),
                    (1, 4, crate::common::highlight::EdgeStatus::Completed),
                    (2, 4, crate::common::highlight::EdgeStatus::Completed),
                    (3, 5, crate::common::highlight::EdgeStatus::Blocked),
                ],
                "d 双入（a、b），e 前置 c 阻塞染红，边色按前置状态"
            );
        }

        #[test]
        fn dag_edges_to_tasks_outside_spec_are_skipped() {
            let cards = vec![dep_task("a", "in_progress", &["ghost"])];
            let DagWire { model, .. } = dag_task_wire(&fixture(&cards, &[], None, None));
            assert!(model.edges.is_empty(), "前置不在任务集内的边不画");
        }

        #[test]
        fn dag_projection_follows_kpi_filter() {
            use super::super::{KpiKind, ProjectionCache};
            use crate::pages::SpecView;

            let card = fixture(&diamond_card(), &[], None, None);
            let mut cache = ProjectionCache::default();
            let all = cache.get(SpecView::Dag, None, &card).dag.clone();
            assert_eq!(all.model.nodes.len(), 5);
            assert_eq!(all.model.edges.len(), 5);

            let done = cache
                .get(SpecView::Dag, Some(KpiKind::Done), &card)
                .dag
                .clone();
            let labels: Vec<&str> = done.model.nodes.iter().map(|n| n.label.as_str()).collect();
            assert_eq!(labels, vec!["a", "b"]);
            assert_eq!(done.model.edges.len(), 1);
        }
    }
}
