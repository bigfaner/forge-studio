//! 显示词表正本：内核状态枚举经页面侧 `From` 映射为中文显示值，字符串原文经反查函数
//! 映射；标识、时间、事件名、报告人同走本模块，页面不自行拼内部值。

use forge_dispatch::studio_read::ScheduleCloseKind;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_task::machines::TaskStatus;

use crate::common::status::{objective_status_of, objective_variant, spec_status_of, spec_variant};
use crate::common::widgets::PillVariant;

/// 状态胶囊显示值：词表中文 + 词色（与 `HistoryPill` 同构的轻量展示值）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusLabel {
    pub label: &'static str,
    pub variant: PillVariant,
}

pub(crate) const UNKNOWN_STATUS: &str = "未知状态";
pub(crate) const ENTRY_FOREIGN_LABEL: &str = "被手改";
pub(crate) const ENTRY_MISSING_LABEL: &str = "未安装";
pub(crate) const ORIGIN_BUILTIN_LABEL: &str = "Forge 内置";
pub(crate) const APP_BUILTIN_LABEL: &str = "应用内置";
pub(crate) const SUBAGENT_KIND_LABEL: &str = "子代理";

#[must_use]
pub fn app_builtin_label(app_display: &str) -> String {
    format!("{app_display}内置")
}
pub(crate) const FORGE_CLI_PLACEHOLDER: &str = "<Forge CLI 路径>";
pub(crate) const FORGE_CLI_NOT_FOUND_LABEL: &str = "未找到 Forge CLI";
pub(crate) const FORGE_CLI_NOT_FOUND_NOTE: &str = "未找到 Forge CLI，片段以占位路径展示";

impl From<SpecStatus> for StatusLabel {
    fn from(status: SpecStatus) -> Self {
        Self {
            label: status.label(),
            variant: spec_variant(spec_key(status)),
        }
    }
}

#[must_use]
const fn spec_key(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "draft",
        SpecStatus::AwaitingApproval => "awaiting_approval",
        SpecStatus::Approved => "approved",
        SpecStatus::InProgress => "in_progress",
        SpecStatus::AwaitingAcceptance => "awaiting_acceptance",
        SpecStatus::Completed => "completed",
        SpecStatus::Discarded => "discarded",
    }
}

impl From<TaskStatus> for StatusLabel {
    fn from(status: TaskStatus) -> Self {
        Self {
            label: task_label(status),
            variant: task_variant(status),
        }
    }
}

impl From<ObjectiveStatus> for StatusLabel {
    fn from(status: ObjectiveStatus) -> Self {
        Self {
            label: status.label(),
            variant: objective_variant(objective_key(status)),
        }
    }
}

#[must_use]
fn objective_key(status: ObjectiveStatus) -> &'static str {
    match status {
        ObjectiveStatus::Pending => "pending",
        ObjectiveStatus::InProgress => "in_progress",
        ObjectiveStatus::AwaitingAcceptance => "awaiting_acceptance",
        ObjectiveStatus::Completed => "completed",
    }
}

#[must_use]
const fn task_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Pending => "待办",
        TaskStatus::InProgress => "进行中",
        TaskStatus::Completed => "已完成",
        TaskStatus::Blocked => "阻塞",
        TaskStatus::Suspended => "挂起",
        TaskStatus::Interrupted => "已中断",
        TaskStatus::Skipped => "已跳过",
        TaskStatus::Rejected => "已拒绝",
    }
}

/// 任务状态词色：已完成绿、阻塞 / 已中断 / 已拒绝红、其余灰。
#[must_use]
const fn task_variant(status: TaskStatus) -> PillVariant {
    match status {
        TaskStatus::Completed => PillVariant::Green,
        TaskStatus::Blocked | TaskStatus::Interrupted | TaskStatus::Rejected => PillVariant::Red,
        _ => PillVariant::Gray,
    }
}

fn task_status_of(status: &str) -> Option<TaskStatus> {
    TaskStatus::all()
        .into_iter()
        .find(|known| known.as_str() == status)
}

/// 规格（七态）状态字符串 → 显示词；未知值落「未知状态」，不回显原值。
#[must_use]
pub fn spec_status_label(status: &str) -> StatusLabel {
    spec_status_of(status).map_or_else(unknown_label, Into::into)
}

/// 任务（八态）状态字符串 → 显示词；未知值落「未知状态」，不回显原值。
#[must_use]
pub fn task_status_label(status: &str) -> StatusLabel {
    task_status_of(status).map_or_else(unknown_label, Into::into)
}

/// AC 三态词表：已达成绿、未达成中性灰、未承接浅蓝 Accent。
#[must_use]
pub fn ac_status_label(status: &str) -> StatusLabel {
    let (label, variant) = match status {
        "met" => ("已达成", PillVariant::Green),
        "unmet" => ("未达成", PillVariant::Gray),
        "uncovered" => ("未承接", PillVariant::Accent),
        _ => (UNKNOWN_STATUS, PillVariant::Gray),
    };
    StatusLabel { label, variant }
}

/// 里程碑 / 目标（四态）状态字符串 → 显示词；未知值落「未知状态」，不回显原值。
#[must_use]
pub fn objective_status_label(status: &str) -> StatusLabel {
    objective_status_of(status).map_or_else(unknown_label, Into::into)
}

const fn unknown_label() -> StatusLabel {
    StatusLabel {
        label: UNKNOWN_STATUS,
        variant: PillVariant::Gray,
    }
}

/// 调度运行态词表：运行中绿 / 待派发琥珀 / 失败红 / 其余「未知状态」灰。
#[must_use]
pub fn run_status_label(status: &str) -> StatusLabel {
    let (label, variant) = match status {
        "running" => ("运行中", PillVariant::Green),
        "dispatching" => ("待派发", PillVariant::Amber),
        "failed" => ("失败", PillVariant::Red),
        _ => (UNKNOWN_STATUS, PillVariant::Gray),
    };
    StatusLabel { label, variant }
}

/// 结算结果词表：成功绿 / 受阻红 / 其余「未知状态」灰。
#[must_use]
pub fn settle_result_label(result: &str) -> StatusLabel {
    let (label, variant) = match result {
        "success" => ("已结算", PillVariant::Green),
        "blocked" => ("受阻", PillVariant::Red),
        _ => (UNKNOWN_STATUS, PillVariant::Gray),
    };
    StatusLabel { label, variant }
}

/// Bug 状态胶囊词表：待修复红 / 已修复绿 / 无法复现琥珀 / 已关闭灰；未知值落「未知状态」。
#[must_use]
pub fn bug_status_pill(status: &str) -> StatusLabel {
    let (label, variant) = match status {
        "open" => ("待修复", PillVariant::Red),
        "fixed" => ("已修复", PillVariant::Green),
        "unresolved" => ("无法复现", PillVariant::Amber),
        "closed" => ("已关闭", PillVariant::Gray),
        _ => (UNKNOWN_STATUS, PillVariant::Gray),
    };
    StatusLabel { label, variant }
}

/// Bug 状态词表：待修复 / 已修复 / 无法复现 / 已关闭；未知值落「未知状态」。
#[must_use]
pub fn bug_status_label(status: &str) -> &'static str {
    bug_status_pill(status).label
}

#[must_use]
pub fn review_verdict_label(passed: bool) -> StatusLabel {
    if passed {
        StatusLabel {
            label: "复核 · 通过",
            variant: PillVariant::Green,
        }
    } else {
        StatusLabel {
            label: "复核 · 未通过",
            variant: PillVariant::Red,
        }
    }
}

#[must_use]
pub const fn gate_verdict_label(passed: bool) -> &'static str {
    if passed { "通过" } else { "未通过" }
}

impl From<ScheduleCloseKind> for StatusLabel {
    fn from(kind: ScheduleCloseKind) -> Self {
        match kind {
            ScheduleCloseKind::AutoCompleted => StatusLabel {
                label: "已完成",
                variant: PillVariant::Green,
            },
            ScheduleCloseKind::ManualStopped => StatusLabel {
                label: "已停止",
                variant: PillVariant::Gray,
            },
        }
    }
}

#[must_use]
pub fn schedule_close_kind_label(kind: &str) -> StatusLabel {
    match kind {
        "auto_completed" => ScheduleCloseKind::AutoCompleted.into(),
        "manual_stopped" => ScheduleCloseKind::ManualStopped.into(),
        "replaced" => StatusLabel {
            label: "已替换",
            variant: PillVariant::Gray,
        },
        _ => unknown_label(),
    }
}

#[must_use]
pub const fn schedule_node_state_label(done: bool, is_head: bool) -> StatusLabel {
    if done {
        StatusLabel {
            label: "已完成",
            variant: PillVariant::Green,
        }
    } else if is_head {
        StatusLabel {
            label: "当前执行",
            variant: PillVariant::Amber,
        }
    } else {
        StatusLabel {
            label: "排队中",
            variant: PillVariant::Gray,
        }
    }
}

#[must_use]
pub const fn enabled_message(enabled: bool) -> &'static str {
    if enabled { "已启用" } else { "已禁用" }
}

pub const LOOP_SOURCE_LABEL: &str = "循环";

#[must_use]
pub fn tier_label(tier: &str) -> &'static str {
    match tier {
        "ui" => "界面",
        "public-api" => "对外接口",
        "internal-api" => "内部接口",
        "function" => "纯逻辑",
        "chore" => "工程事务",
        "docs" => "文档",
        _ => UNKNOWN_STATUS,
    }
}

/// 长标识降级：uuid 只取前 8 位作次要信息，全文进 tooltip 由调用方排版。
#[must_use]
pub fn short_id(id: &str) -> &str {
    let end = id
        .char_indices()
        .nth(8)
        .map_or(id.len(), |(index, _)| index);
    &id[..end]
}

/// 时间显示词：RFC3339 原文 → 本地时区短格式（到分钟，无 T/Z）；不可解析原文返回。
#[must_use]
pub fn time_label(at: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(at) {
        Ok(time) => time
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        Err(_) => at.trim().to_owned(),
    }
}

/// 事件名中文词表（dispatch 六流封闭词表 + 任务记录动作）；未知值原文返回。
#[must_use]
pub fn event_label(event: &str) -> String {
    if let Some((from, to)) = transition_parts(event) {
        return format!(
            "流转：{}→{}",
            task_status_label(from).label,
            task_status_label(to).label
        );
    }
    match event {
        "run.opened" => "运行开始".into(),
        "run.driver_attached" => "驱动接入".into(),
        "run.driver_detached" => "驱动断开".into(),
        "run.ended" => "运行结束".into(),
        "run.non_progress_stop" => "无进展停止".into(),
        "run.flywheel_recorded" => "飞轮记录".into(),
        "attempt.claimed" | "claimTask" => "领取任务".into(),
        "attempt.expected_type" => "登记执行类型".into(),
        "attempt.worker_started" => "任务开始执行".into(),
        "attempt.agent_type_mismatch" => "执行类型不符".into(),
        "attempt.submit_reminded" => "提醒结算".into(),
        "attempt.worker_stopped" => "任务停止".into(),
        "attempt.settled" => "任务结算".into(),
        "attempt.stalled" => "任务停滞".into(),
        "attempt.released" | "releaseClaimedTask" => "释放任务".into(),
        "triage.requested" => "待裁决受理".into(),
        "triage.analyst_dispatched" => "裁决分析派发".into(),
        "triage.submitted" => "裁决提交".into(),
        "triage.cache_replayed" => "裁决缓存回放".into(),
        "schedule.created" => "排程创建".into(),
        "schedule.updated" => "排程更新".into(),
        "schedule.node_done" => "排程节点完成".into(),
        "schedule.stopped" => "排程停止".into(),
        "escalation.opened" => "升级提问".into(),
        "escalation.resolved" => "升级解决".into(),
        "submitTask" => "提交结算".into(),
        "unblockTask" => "解除阻塞".into(),
        "reviseAndRequeue" => "修改重派".into(),
        "auto-block" => "自动阻塞".into(),
        "auto-restore" => "自动恢复".into(),
        "rejectLanding" => "拒绝结算".into(),
        "reviewTaskAc" => "复核验收".into(),
        "transitionTask" => "流转任务".into(),
        "task-record" => "任务记录".into(),
        other => other.to_owned(),
    }
}

/// `base:from→to` 或裸 `from→to` 形态的流转 kind 拆分（base 内不含 `→`）。
fn transition_parts(kind: &str) -> Option<(&str, &str)> {
    let rest = match kind.split_once(':') {
        Some((base, rest)) if !base.contains('→') => rest,
        _ => kind,
    };
    rest.split_once('→')
}

/// 操作者显示词：来源封闭词表取中文，unknown / 空 / 占位落「未知」，其余原文。
#[must_use]
pub fn actor_label(actor: Option<&str>) -> String {
    match actor.map(str::trim) {
        None | Some("" | "-" | "unknown") => "未知".to_owned(),
        Some("plugin") => "插件".to_owned(),
        Some("plugin-tool") => "插件工具".to_owned(),
        Some("ui") => "界面".to_owned(),
        Some("core") => "内核".to_owned(),
        Some("program") => "程序".to_owned(),
        Some("tool") => "工具".to_owned(),
        Some("human") => "人".to_owned(),
        Some(other) => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::widgets::{EntryStatus, status_pill_variant, status_word};
    use forge_spec::machines::SpecStatus;
    use forge_task::machines::TaskStatus;

    #[test]
    fn spec_label_covers_all_seven_states() {
        let expected = [
            (SpecStatus::Draft, "草稿"),
            (SpecStatus::AwaitingApproval, "待评审"),
            (SpecStatus::Approved, "已批准"),
            (SpecStatus::InProgress, "实现中"),
            (SpecStatus::AwaitingAcceptance, "待验收"),
            (SpecStatus::Completed, "已完成"),
            (SpecStatus::Discarded, "已废弃"),
        ];
        for (status, label) in expected {
            let displayed: StatusLabel = status.into();
            assert_eq!(displayed.label, label, "{label} 词表值");
            assert_eq!(
                displayed.variant,
                spec_variant(spec_key(status)),
                "{label} 词色与既有配色一致"
            );
        }
    }

    #[test]
    fn task_label_covers_all_eight_states() {
        let expected = [
            (TaskStatus::Pending, "待办"),
            (TaskStatus::InProgress, "进行中"),
            (TaskStatus::Completed, "已完成"),
            (TaskStatus::Blocked, "阻塞"),
            (TaskStatus::Suspended, "挂起"),
            (TaskStatus::Interrupted, "已中断"),
            (TaskStatus::Skipped, "已跳过"),
            (TaskStatus::Rejected, "已拒绝"),
        ];
        for (status, label) in expected {
            let displayed: StatusLabel = status.into();
            assert_eq!(displayed.label, label, "{label} 词表值");
            assert_eq!(
                task_status_label(status.as_str()),
                displayed,
                "{label} 字符串反查与枚举映射一致"
            );
        }
    }

    #[test]
    fn objective_label_covers_all_four_states() {
        let expected = [
            (ObjectiveStatus::Pending, "待开始"),
            (ObjectiveStatus::InProgress, "进行中"),
            (ObjectiveStatus::AwaitingAcceptance, "待验收"),
            (ObjectiveStatus::Completed, "已完成"),
        ];
        for (status, label) in expected {
            let displayed: StatusLabel = status.into();
            assert_eq!(displayed.label, label, "{label} 词表值");
            assert_eq!(
                displayed.variant,
                objective_variant(objective_key(status)),
                "{label} 词色与既有配色一致"
            );
        }
    }

    #[test]
    fn task_variant_dye_rules() {
        assert_eq!(
            TaskStatus::Completed.into_label_variant(),
            PillVariant::Green
        );
        assert_eq!(TaskStatus::Blocked.into_label_variant(), PillVariant::Red);
        assert_eq!(
            TaskStatus::Interrupted.into_label_variant(),
            PillVariant::Red
        );
        assert_eq!(TaskStatus::Rejected.into_label_variant(), PillVariant::Red);
        assert_eq!(TaskStatus::Pending.into_label_variant(), PillVariant::Gray);
        assert_eq!(
            TaskStatus::InProgress.into_label_variant(),
            PillVariant::Gray
        );
        assert_eq!(
            TaskStatus::Suspended.into_label_variant(),
            PillVariant::Gray
        );
        assert_eq!(TaskStatus::Skipped.into_label_variant(), PillVariant::Gray);
    }

    #[test]
    fn ac_status_covers_three_states_and_unknown() {
        assert_eq!(
            ac_status_label("met"),
            StatusLabel {
                label: "已达成",
                variant: PillVariant::Green
            }
        );
        assert_eq!(
            ac_status_label("unmet"),
            StatusLabel {
                label: "未达成",
                variant: PillVariant::Gray
            }
        );
        assert_eq!(
            ac_status_label("uncovered"),
            StatusLabel {
                label: "未承接",
                variant: PillVariant::Accent
            }
        );
        assert_eq!(
            ac_status_label("ghost"),
            StatusLabel {
                label: UNKNOWN_STATUS,
                variant: PillVariant::Gray
            }
        );
        assert_eq!(
            ac_status_label(""),
            StatusLabel {
                label: UNKNOWN_STATUS,
                variant: PillVariant::Gray
            }
        );
    }

    #[test]
    fn entry_status_foreign_maps_to_hand_edited_label() {
        assert_eq!(status_word(EntryStatus::Foreign), "被手改");
        assert_eq!(status_pill_variant(EntryStatus::Foreign), PillVariant::Gray);
    }

    #[test]
    fn bug_status_unknown_falls_back_to_unknown_status() {
        assert_eq!(
            bug_status_pill("open"),
            StatusLabel {
                label: "待修复",
                variant: PillVariant::Red
            }
        );
        assert_eq!(
            bug_status_pill("fixed"),
            StatusLabel {
                label: "已修复",
                variant: PillVariant::Green
            }
        );
        assert_eq!(
            bug_status_pill("unresolved"),
            StatusLabel {
                label: "无法复现",
                variant: PillVariant::Amber
            }
        );
        assert_eq!(
            bug_status_pill("closed"),
            StatusLabel {
                label: "已关闭",
                variant: PillVariant::Gray
            }
        );
        assert_eq!(bug_status_label("ghost"), UNKNOWN_STATUS);
        assert_eq!(bug_status_label(""), UNKNOWN_STATUS);
        assert_eq!(
            bug_status_pill("ghost"),
            StatusLabel {
                label: UNKNOWN_STATUS,
                variant: PillVariant::Gray
            }
        );
    }

    #[test]
    fn app_builtin_and_subagent_words_use_agent_display_name() {
        assert_eq!(app_builtin_label("Codex"), "Codex内置");
        assert_eq!(SUBAGENT_KIND_LABEL, "子代理");
    }
    #[test]
    fn string_lookup_falls_back_to_unknown() {
        assert_eq!(spec_status_label("awaiting_acceptance").label, "待验收");
        assert_eq!(spec_status_label("ghost").label, UNKNOWN_STATUS);
        assert_eq!(task_status_label("blocked").label, "阻塞");
        assert_eq!(task_status_label("ghost").label, UNKNOWN_STATUS);
        assert_eq!(objective_status_label("pending").label, "待开始");
        assert_eq!(objective_status_label("ghost").label, UNKNOWN_STATUS);
    }

    #[test]
    fn run_status_words() {
        assert_eq!(run_status_label("running").label, "运行中");
        assert_eq!(run_status_label("running").variant, PillVariant::Green);
        assert_eq!(run_status_label("dispatching").label, "待派发");
        assert_eq!(run_status_label("failed").label, "失败");
        assert_eq!(run_status_label("ghost").label, UNKNOWN_STATUS);
    }

    #[test]
    fn short_id_takes_leading_eight_chars() {
        let uuid = "69d27e79-fd16-4968-9306-42cd8c6a9275";
        assert_eq!(short_id(uuid), "69d27e79");
        assert_eq!(short_id("短标识"), "短标识");
        assert_eq!(short_id(""), "");
    }

    #[test]
    fn time_label_outputs_local_short_format_without_iso_markers() {
        let displayed = time_label("2026-12-21T07:01:42.619Z");
        assert!(
            !displayed.contains('T') && !displayed.contains('Z'),
            "短格式不含 ISO 标记：{displayed}"
        );
        let (date, clock) = displayed.split_once(' ').expect("日期与时分以空格分隔");
        let mut date_parts = date.split('-');
        assert_eq!(date_parts.next().map(str::len), Some(4), "年份四位：{date}");
        for part in date_parts.chain(clock.split(':')) {
            assert_eq!(part.len(), 2, "月日时分均为两位：{displayed}");
        }
    }

    #[test]
    fn time_label_keeps_unparseable_text() {
        assert_eq!(time_label("2026-01-01"), "2026-01-01");
        assert_eq!(time_label("  "), "");
    }

    #[test]
    fn event_label_covers_dispatch_vocabulary() {
        assert_eq!(event_label("attempt.claimed"), "领取任务");
        assert_eq!(event_label("attempt.worker_started"), "任务开始执行");
        assert_eq!(event_label("attempt.settled"), "任务结算");
        assert_eq!(event_label("escalation.opened"), "升级提问");
        assert_eq!(event_label("schedule.stopped"), "排程停止");
        assert_eq!(event_label("run.ended"), "运行结束");
        assert_eq!(event_label("triage.submitted"), "裁决提交");
    }

    #[test]
    fn event_label_covers_task_record_verbs_and_transitions() {
        assert_eq!(event_label("claimTask"), "领取任务");
        assert_eq!(event_label("submitTask"), "提交结算");
        assert_eq!(event_label("rejectLanding"), "拒绝结算");
        assert_eq!(event_label("reviewTaskAc"), "复核验收");
        assert_eq!(event_label("pending→in_progress"), "流转：待办→进行中");
        assert_eq!(
            event_label("task-record:pending→in_progress"),
            "流转：待办→进行中"
        );
        assert_eq!(event_label("dash:—→blocked"), "流转：未知状态→阻塞");
    }

    #[test]
    fn event_label_keeps_unknown_text() {
        assert_eq!(event_label("自定义标题"), "自定义标题");
        assert_eq!(event_label("pending"), "pending");
    }

    #[test]
    fn actor_label_maps_sources_and_unknowns() {
        assert_eq!(actor_label(Some("plugin")), "插件");
        assert_eq!(actor_label(Some("plugin-tool")), "插件工具");
        assert_eq!(actor_label(Some("ui")), "界面");
        assert_eq!(actor_label(Some("core")), "内核");
        assert_eq!(actor_label(Some("program")), "程序");
        assert_eq!(actor_label(Some("tool")), "工具");
        assert_eq!(actor_label(Some("human")), "人");
        assert_eq!(actor_label(Some("unknown")), "未知");
        assert_eq!(actor_label(Some("")), "未知");
        assert_eq!(actor_label(None), "未知");
        assert_eq!(actor_label(Some("faner")), "faner");
    }

    #[test]
    fn schedule_close_kind_words() {
        let auto = StatusLabel::from(ScheduleCloseKind::AutoCompleted);
        assert_eq!(auto.label, "已完成");
        assert_eq!(auto.variant, PillVariant::Green);
        let manual = StatusLabel::from(ScheduleCloseKind::ManualStopped);
        assert_eq!(manual.label, "已停止");
        assert_eq!(manual.variant, PillVariant::Gray);
        assert_eq!(schedule_close_kind_label("auto_completed"), auto);
        assert_eq!(schedule_close_kind_label("manual_stopped"), manual);
        assert_eq!(schedule_close_kind_label("replaced").label, "已替换");
        assert_eq!(schedule_close_kind_label("ghost").label, UNKNOWN_STATUS);
        assert_eq!(schedule_node_state_label(true, false).label, "已完成");
        assert_eq!(schedule_node_state_label(false, true).label, "当前执行");
        assert_eq!(schedule_node_state_label(false, false).label, "排队中");
    }

    #[test]
    fn enabled_message_maps_boolean() {
        assert_eq!(enabled_message(true), "已启用");
        assert_eq!(enabled_message(false), "已禁用");
    }

    trait IntoLabelVariant {
        fn into_label_variant(self) -> PillVariant;
    }

    impl IntoLabelVariant for TaskStatus {
        fn into_label_variant(self) -> PillVariant {
            StatusLabel::from(self).variant
        }
    }
}
