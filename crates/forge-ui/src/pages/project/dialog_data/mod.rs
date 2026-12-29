use forge_dispatch::studio_read::{AcNode, MilestoneXray, RoadmapXray, SpecXray};
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_task::machines::TaskStatus;
use gpui_kit::Entity;
use gpui_kit::SharedString;
use gpui_kit::component::text::TextViewState;

use crate::common::dialogs::{
    DetailAction, DetailDialogData, DetailDialogKind, DetailPill, DetailRow, DetailValue,
    TransitionCheck, TransitionConfirmAction, TransitionDialogData, TransitionEdge,
    TransitionEdgeVerdict,
};
use crate::common::labels::{
    StatusLabel, ac_status_label, objective_status_label, spec_status_label, task_status_label,
};
use crate::common::status::{objective_key, objective_variant};
use crate::common::widgets::{PillVariant, task_transition_edges};
use crate::pages::project::config::HostItem;

#[must_use]
pub fn product_ac_detail_dialog(
    ordinal: usize,
    ac: &AcNode,
    roadmap_slug: &str,
    holders: &[String],
) -> DetailDialogData {
    let status = ac_status_label(if ac.met { "met" } else { "unmet" });
    DetailDialogData {
        headline: None,
        status: Some((status.variant, status.label.into())),
        copy_value: None,
        sections: Vec::new(),
        title: format!("产品 AC #{ordinal}").into(),
        badge: None,
        desc: Some(ac.text.clone().into()),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("所属路线图", roadmap_slug.to_owned()),
            DetailRow::text("承接里程碑", joined_or_none(holders)),
        ],
        markdown: None,
        action: None,
    }
}

#[must_use]
pub fn host_item_detail_dialog(
    item: &HostItem,
    markdown: Entity<TextViewState>,
) -> DetailDialogData {
    DetailDialogData {
        headline: None,
        status: None,
        copy_value: None,
        sections: Vec::new(),
        title: item.dialog_title().into(),
        badge: Some(format!("{} · {}", item.host, item.kind.category()).into()),
        desc: Some("说明".into()),
        kind: DetailDialogKind::Wide,
        rows: vec![
            DetailRow::text("名称", item.name.clone()),
            DetailRow::text("类型", item.kind.category()),
            DetailRow::text("文件", item.file.clone()),
        ],
        markdown: Some(markdown),
        action: None,
    }
}

#[must_use]
pub fn roadmap_detail_dialog(data: &RoadmapXray, action: Option<DetailAction>) -> DetailDialogData {
    let head = &data.roadmap;
    let counts = &data.counts;
    let met = head.product_acs.iter().filter(|ac| ac.met).count();
    let total = head.product_acs.len();
    let product_md = if head.product_acs.is_empty() {
        "—".to_owned()
    } else {
        head.product_acs
            .iter()
            .enumerate()
            .map(|(index, ac)| format!("{}. {} · {}", index + 1, ac.text, met_word(ac.met)))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let milestone_md = if data.milestones.is_empty() {
        "—".to_owned()
    } else {
        data.milestones
            .iter()
            .enumerate()
            .map(|(index, milestone)| {
                format!(
                    "{}. M{} {} · {}",
                    index + 1,
                    index + 1,
                    milestone.title,
                    objective_word(&milestone.status)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    DetailDialogData {
        headline: None,
        status: Some((
            objective_variant(&head.status),
            objective_word(&head.status),
        )),
        copy_value: None,
        sections: vec![
            ("产品 AC".into(), product_md.into()),
            ("里程碑序列".into(), milestone_md.into()),
        ],
        title: head.title.clone().into(),
        badge: None,
        desc: None,
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("标识", head.slug.clone()),
            DetailRow::text(
                "规模",
                format!(
                    "{} 产品 AC · {} 里程碑 · {} Spec · {} 任务",
                    counts.product_acs, counts.milestones, counts.specs, counts.tasks
                ),
            ),
            DetailRow::text("进度", format!("{met}/{total} 产品 AC")),
        ],
        markdown: None,
        action,
    }
}

#[must_use]
pub fn module_ac_detail_dialog(milestone: &MilestoneXray, ai: usize) -> Option<DetailDialogData> {
    let module = milestone.module_acs.get(ai)?;
    let status = ac_status_label(if module.met { "met" } else { "unmet" });
    let address: SharedString = if module.address.is_empty() {
        "—".into()
    } else {
        module.address.clone().into()
    };
    Some(DetailDialogData {
        headline: None,
        status: Some((status.variant, status.label.into())),
        copy_value: None,
        sections: Vec::new(),
        title: format!("模块 AC #{}", ai + 1).into(),
        badge: None,
        desc: Some(module.text.clone().into()),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("所属里程碑", milestone.title.clone()),
            DetailRow::text("承接产品 AC", address),
            DetailRow::text("挂接 Spec", joined_or_none(&module.spec_slugs)),
        ],
        markdown: None,
        action: None,
    })
}

#[must_use]
pub fn milestone_detail_dialog(
    data: &RoadmapXray,
    ix: usize,
    spec_pills: Vec<DetailPill>,
    action: Option<DetailAction>,
) -> Option<DetailDialogData> {
    let milestone = data.milestones.get(ix)?;
    let met = milestone
        .module_acs
        .iter()
        .filter(|module| module.met)
        .count();
    let holders = unique_of(milestone.module_acs.iter().map(|module| &module.address));
    let module_md = if milestone.module_acs.is_empty() {
        "本里程碑暂无模块 AC".to_owned()
    } else {
        milestone
            .module_acs
            .iter()
            .enumerate()
            .map(|(index, module)| {
                format!("{}. {} · {}", index + 1, module.text, met_word(module.met))
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let addressed: Vec<String> = milestone
        .module_acs
        .iter()
        .filter_map(|module| {
            data.roadmap
                .product_acs
                .iter()
                .position(|ac| ac.id == module.address)
                .map(|position| {
                    format!(
                        "{}. {}",
                        position + 1,
                        data.roadmap.product_acs[position].text
                    )
                })
        })
        .collect();
    let addressed_md = if addressed.is_empty() {
        "—".to_owned()
    } else {
        addressed.join("\n\n")
    };
    Some(DetailDialogData {
        headline: None,
        status: Some((
            objective_variant(&milestone.status),
            objective_word(&milestone.status),
        )),
        copy_value: None,
        title: milestone.title.clone().into(),
        badge: None,
        desc: milestone
            .brief
            .as_deref()
            .filter(|brief| !brief.trim().is_empty())
            .map(SharedString::from),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("标识", format!("M{}", ix + 1)),
            DetailRow::text("模块 AC", format!("{}/{}", met, milestone.module_acs.len())),
            DetailRow::text("承接产品 AC", joined_or_none(&holders)),
            DetailRow {
                label: "挂接 Spec".into(),
                value: DetailValue::Pills(spec_pills),
            },
        ],
        sections: vec![
            ("模块 AC".into(), module_md.into()),
            ("承接产品 AC".into(), addressed_md.into()),
        ],
        markdown: None,
        action,
    })
}

#[must_use]
pub fn spec_detail_dialog(
    data: &RoadmapXray,
    ix: usize,
    doc_pill: DetailPill,
    action: Option<DetailAction>,
) -> Option<DetailDialogData> {
    let spec = data.specs.get(ix)?;
    let holders: Vec<String> = data
        .milestones
        .iter()
        .filter(|milestone| {
            milestone
                .module_acs
                .iter()
                .any(|module| module.spec_slugs.iter().any(|known| known == &spec.slug))
        })
        .map(|milestone| milestone.title.clone())
        .collect();
    let met = spec.acs.iter().filter(|ac| ac.met).count();
    let tasks: Vec<&_> = data
        .tasks
        .iter()
        .filter(|task| task.slug == spec.slug)
        .collect();
    let done = tasks
        .iter()
        .filter(|task| task.status == "completed")
        .count();
    let holder = holders.first().map_or_else(
        || "独立 Spec".to_owned(),
        |milestone| format!("{milestone} › {}", spec.slug),
    );
    let goals_md = spec_goals_md(data, &spec.slug);
    let acs_md = if spec.acs.is_empty() {
        "—".to_owned()
    } else {
        spec.acs
            .iter()
            .enumerate()
            .map(|(index, ac)| format!("{}. {} · {}", index + 1, ac.text, met_word(ac.met)))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let tasks_md = spec_tasks_md(&tasks);
    Some(DetailDialogData {
        headline: None,
        status: None,
        copy_value: None,
        sections: vec![
            ("目标清单".into(), goals_md.into()),
            ("AC 列表".into(), acs_md.into()),
            ("任务组".into(), tasks_md.into()),
        ],
        title: spec.slug.clone().into(),
        badge: Some(spec_word(&spec.status)),
        desc: Some(spec.title.clone().into()),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("标题", spec.title.clone()),
            DetailRow::text("归属链", holder),
            DetailRow::text(
                "AC 达标",
                format!(
                    "{}/{} ({}%)",
                    met,
                    spec.acs.len(),
                    ac_pct(met, spec.acs.len())
                ),
            ),
            DetailRow::text("任务进度", format!("{}/{}", done, tasks.len())),
            DetailRow {
                label: "文档".into(),
                value: DetailValue::Pills(vec![doc_pill]),
            },
        ],
        markdown: None,
        action,
    })
}

fn spec_goals_md(data: &RoadmapXray, spec_slug: &str) -> String {
    let mut goals: Vec<String> = Vec::new();
    for milestone in &data.milestones {
        if !milestone
            .module_acs
            .iter()
            .any(|module| module.spec_slugs.iter().any(|known| known == spec_slug))
        {
            continue;
        }
        for module in &milestone.module_acs {
            if let Some(product) = data
                .roadmap
                .product_acs
                .iter()
                .find(|ac| ac.id == module.address)
                && !goals.contains(&product.text)
            {
                goals.push(product.text.clone());
            }
        }
    }
    if goals.is_empty() {
        "—".to_owned()
    } else {
        goals
            .iter()
            .enumerate()
            .map(|(index, text)| format!("{}. {text}", index + 1))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

fn spec_tasks_md(tasks: &[&forge_dispatch::studio_read::TaskXray]) -> String {
    if tasks.is_empty() {
        return "—".to_owned();
    }
    let mut grouped: Vec<String> = Vec::new();
    for status in [
        "pending",
        "in_progress",
        "blocked",
        "suspended",
        "interrupted",
        "completed",
        "skipped",
        "rejected",
    ] {
        let group: Vec<String> = tasks
            .iter()
            .filter(|task| task.status == status)
            .map(|task| format!("- {} {}", task.local_id, task.title))
            .collect();
        if !group.is_empty() {
            let label = task_status_label(status).label;
            grouped.push(format!("**{label}**\n\n{}", group.join("\n")));
        }
    }
    if grouped.is_empty() {
        "—".to_owned()
    } else {
        grouped.join("\n\n")
    }
}

#[must_use]
pub fn spec_ac_detail_dialog(
    spec: &SpecXray,
    ai: usize,
    task_pills: Vec<DetailPill>,
    action: Option<DetailAction>,
) -> Option<DetailDialogData> {
    let ac = spec.acs.get(ai)?;
    let status = ac_status_label(if ac.met { "met" } else { "unmet" });
    Some(DetailDialogData {
        headline: None,
        status: Some((status.variant, status.label.into())),
        copy_value: None,
        sections: Vec::new(),
        title: format!("Spec AC #{} · {}", ai + 1, spec.title).into(),
        badge: None,
        desc: Some(ac.text.clone().into()),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("所属 Spec", spec.slug.clone()),
            DetailRow {
                label: "覆盖任务".into(),
                value: DetailValue::Pills(task_pills),
            },
        ],
        markdown: None,
        action,
    })
}

#[must_use]
pub fn milestone_transition_dialog(
    title: &str,
    status: ObjectiveStatus,
    edges: Vec<TransitionEdge>,
    on_confirm: TransitionConfirmAction,
) -> TransitionDialogData {
    TransitionDialogData {
        title: format!("状态流转 · milestone {title}").into(),
        status_variant: objective_variant(objective_key(status)),
        status_label: status.label().into(),
        checks: Vec::new(),
        docs: Vec::new(),
        edges,
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

#[must_use]
pub fn roadmap_transition_dialog(
    slug: &str,
    status: ObjectiveStatus,
    edges: Vec<TransitionEdge>,
    on_confirm: TransitionConfirmAction,
) -> TransitionDialogData {
    TransitionDialogData {
        title: format!("状态流转 · roadmap {slug}").into(),
        status_variant: objective_variant(objective_key(status)),
        status_label: status.label().into(),
        checks: Vec::new(),
        docs: Vec::new(),
        edges,
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

#[must_use]
pub fn ac_transition_dialog(
    title: &str,
    ac_text: &str,
    current_met: bool,
    on_confirm: TransitionConfirmAction,
) -> TransitionDialogData {
    let from = ac_status_label(if current_met { "met" } else { "unmet" });
    let to = ac_status_label(if current_met { "unmet" } else { "met" });
    TransitionDialogData {
        title: SharedString::from(title.to_owned()),
        status_variant: from.variant,
        status_label: from.label.into(),
        checks: Vec::new(),
        docs: Vec::new(),
        edges: vec![TransitionEdge {
            id: SharedString::from("ac-tr-toggle"),
            from_label: from.label.into(),
            from_variant: from.variant,
            to_label: to.label.into(),
            to_variant: to.variant,
            verdict: TransitionEdgeVerdict::Switchable,
            description: SharedString::from(ac_text.to_owned()),
            blocked_reason: None,
        }],
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

#[must_use]
pub fn spec_transition_dialog(
    slug: &str,
    status: SpecStatus,
    edges: Vec<TransitionEdge>,
    on_confirm: TransitionConfirmAction,
) -> TransitionDialogData {
    TransitionDialogData {
        title: format!("状态流转 · spec {slug}").into(),
        status_variant: match status {
            SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance => PillVariant::Amber,
            SpecStatus::Completed => PillVariant::Green,
            _ => PillVariant::Gray,
        },
        status_label: status.label().into(),
        checks: Vec::new(),
        docs: Vec::new(),
        edges,
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

#[must_use]
pub fn spec_reject_dialog(slug: &str, on_confirm: TransitionConfirmAction) -> TransitionDialogData {
    let from = StatusLabel::from(SpecStatus::AwaitingAcceptance);
    let to = StatusLabel::from(SpecStatus::InProgress);
    TransitionDialogData {
        title: format!("状态流转 · spec {slug}").into(),
        status_variant: from.variant,
        status_label: SharedString::from(from.label),
        checks: vec![TransitionCheck {
            label: "规格在待裁决清单（待验收行）".into(),
            passed: true,
        }],
        docs: Vec::new(),
        edges: vec![TransitionEdge {
            id: "reject-in-progress".into(),
            from_label: SharedString::from(from.label),
            from_variant: from.variant,
            to_label: SharedString::from(to.label),
            to_variant: to.variant,
            verdict: TransitionEdgeVerdict::NoteRequired,
            description: "打回实现：存在未达成项，须填说明。".into(),
            blocked_reason: None,
        }],
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

#[must_use]
pub fn task_transition_dialog(
    label: &str,
    status: TaskStatus,
    on_confirm: TransitionConfirmAction,
) -> TransitionDialogData {
    let status_label = task_status_label(status.as_str());
    TransitionDialogData {
        title: format!("状态流转 · task {label}").into(),
        status_variant: status_label.variant,
        status_label: SharedString::from(status_label.label),
        checks: Vec::new(),
        docs: Vec::new(),
        edges: task_transition_edges(status),
        on_confirm: Some(on_confirm),
        on_docs: None,
    }
}

fn met_word(met: bool) -> &'static str {
    ac_status_label(if met { "met" } else { "unmet" }).label
}

fn objective_word(status: &str) -> SharedString {
    objective_status_label(status).label.into()
}

fn spec_word(status: &str) -> SharedString {
    spec_status_label(status).label.into()
}

#[expect(
    clippy::cast_precision_loss,
    reason = "AC 达标率展示用百分比，计数在此量级无精度风险"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "round 后取值范围 0..=100，截断不发生"
)]
#[expect(clippy::cast_sign_loss, reason = "达标率恒为非负百分比")]
fn ac_pct(met: usize, total: usize) -> u64 {
    if total == 0 {
        0
    } else {
        (met as f32 / total as f32 * 100.).round() as u64
    }
}

fn joined_or_none(parts: &[String]) -> SharedString {
    if parts.is_empty() {
        "无".into()
    } else {
        parts.join("、").into()
    }
}

fn unique_of<'a>(items: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        if !item.is_empty() && !seen.contains(item) {
            seen.push(item.clone());
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_ac_dialog_unifies_title_holders_and_status() {
        let ac = AcNode {
            id: "ac-1".into(),
            text: "用户可打开弹窗".into(),
            met: true,
        };
        let holders = vec!["M1 底座".to_owned(), "M2 闭环".to_owned()];
        let from_milestone = product_ac_detail_dialog(2, &ac, "rm-v5", &holders);
        let from_xray = product_ac_detail_dialog(2, &ac, "rm-v5", &holders);

        assert_eq!(from_milestone.title, "产品 AC #2");
        assert_eq!(from_milestone.title, from_xray.title);
        assert_eq!(from_milestone.badge, None);
        assert_eq!(
            from_milestone.status,
            Some((PillVariant::Green, "已达成".into()))
        );
        assert_eq!(from_milestone.status, from_xray.status);

        let holder_row = from_milestone
            .rows
            .iter()
            .find(|row| row.label == "承接里程碑")
            .unwrap();
        match &holder_row.value {
            DetailValue::Text(text) => assert_eq!(text.as_ref(), "M1 底座、M2 闭环"),
            _ => panic!("expected text row"),
        }
    }

    #[test]
    fn spec_ac_dialog_omits_placeholder_commit_and_gate_rows() {
        let spec = SpecXray {
            slug: "demo-spec".into(),
            title: "示例规格".into(),
            status: "in_progress".into(),
            milestone_id: None,
            acs: vec![AcNode {
                id: "s-ac-1".into(),
                text: "渲染无占位行".into(),
                met: false,
            }],
        };
        let dialog = spec_ac_detail_dialog(&spec, 0, Vec::new(), None).unwrap();
        let labels: Vec<&str> = dialog.rows.iter().map(|row| row.label.as_ref()).collect();
        assert_eq!(labels, vec!["所属 Spec", "覆盖任务"]);
        assert_eq!(dialog.status, Some((PillVariant::Gray, "未达成".into())));
        assert_eq!(dialog.badge, None);
    }
}
