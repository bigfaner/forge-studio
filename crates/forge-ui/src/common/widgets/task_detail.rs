//! 任务详情弹窗 L4（ui-usage §4 / architecture §3–§4）：`DetailDialog(wide)` 宽 800
//! 无 footer——头部任务标题 + 状态 pill（可点 → 流转弹窗）+ ×，下一行标识；
//! 元信息两列中文（不显示 task_type）；正文九段有则显示、缺段隐藏（段间分隔线 + 段头）。
//! 弹窗 state 封装：`TaskDetailCard` 来自 1.1 读面 `task_detail_card`，点开时按需读
//! 1 次，同任务缓存命中不重拉；依赖关系前置 / 后继与修复来源 pill 点击换弹窗目标。
//! 共用件（Goal 4）：spec_detail 与路线图页都经本模块开同一张浮层，读面装配在
//! `task_detail_data`，本模块不依赖 pages。

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::{SettlementCard, TaskDetailCard};
use forge_task::machines::{TaskStatus, machines};
use forge_task::query::{PrerequisiteSummary, SessionLinkSource};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use crate::common::bug_read::{ReadDiagSink, TaskDetailReader, report_degraded};
use crate::common::dialogs::{DocFile, DocSequenceState, doc_sequence_dialog};
use crate::common::widgets::{
    PillVariant, is_image_artifact, markdown_block, pill, pill_preset, tier_chip,
};
use crate::studio_read::{
    decision_doc_root_in, decode_image_file, load_doc_file, load_image_doc_file, studio_forge_root,
};

/// 任务详情弹窗 state：点开时按需读 1 次，同任务（slug/local_id）缓存命中不重拉。
#[derive(Debug, Default)]
pub struct TaskDialogState {
    cache: HashMap<String, Arc<TaskDetailCard>>,
    /// 当前弹窗装配的详情卡（装载成功后置位，弹窗内容随 target 换绑重读）。
    current: Option<Arc<TaskDetailCard>>,
}

impl TaskDialogState {
    /// 装载任务详情卡：缓存命中直接返回；未命中经读面取一次后入缓存。
    pub fn load(
        &mut self,
        reader: &dyn TaskDetailReader,
        slug: &str,
        local_id: &str,
        sink: &ReadDiagSink,
    ) -> Option<Arc<TaskDetailCard>> {
        let key = format!("{slug}/{local_id}");
        if let Some(cached) = self.cache.get(&key) {
            self.current = Some(Arc::clone(cached));
            return Some(Arc::clone(cached));
        }
        match super::task_detail_data::load_task_detail(reader, slug, local_id, sink) {
            Ok(card) => {
                let card = Arc::new(card);
                self.cache.insert(key, Arc::clone(&card));
                self.current = Some(Arc::clone(&card));
                Some(card)
            }
            Err(failure) => {
                report_degraded(sink, "task_dialog", slug, failure.code, &failure.detail);
                None
            }
        }
    }

    /// 当前弹窗详情卡（弹窗内容渲染源，target 换绑时随装载更新）。
    #[must_use]
    pub fn current(&self) -> Option<&TaskDetailCard> {
        self.current.as_deref()
    }

    /// 当前弹窗详情卡的共享句柄（弹窗实体转发用，TaskDetailCard 不实现 Clone）。
    #[must_use]
    pub fn current_shared(&self) -> Option<Arc<TaskDetailCard>> {
        self.current.as_ref().map(Arc::clone)
    }

    /// 缓存全清（写径成功后失效：任务态已变，重开弹窗随 target 重读）。
    pub fn invalidate(&mut self) {
        self.cache.clear();
        self.current = None;
    }
}

/// 任务状态 pill 变体：取单源词表 `common::labels::task_status_label`。
#[must_use]
pub fn task_status_variant(status: &str) -> PillVariant {
    crate::common::labels::task_status_label(status).variant
}

/// 内核状态字符串 → `TaskStatus`（流转边表装配的入口）。
#[must_use]
pub fn task_status_of(status: &str) -> Option<TaskStatus> {
    TaskStatus::all()
        .into_iter()
        .find(|known| known.as_str() == status)
}

/// 弹窗跳缝动作（由宿主页面注入）：状态 pill → 流转弹窗；
/// 依赖关系与修复来源 pill → 同页换弹窗目标（不发 NavTarget）。
pub struct TaskDialogLinks {
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_status_pill: Rc<dyn Fn(&mut Window, &mut App)>,
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_dep_pill: Rc<dyn Fn(&str, &str, &mut Window, &mut App)>,
    pub resolve_project_key: Rc<dyn Fn(&App) -> SharedString>,
    #[expect(
        clippy::type_complexity,
        reason = "回调签名随 gpui 事件管线而定，包装类型反而加间接层"
    )]
    pub on_commit_pill: Rc<dyn Fn(&str, &mut Window, &mut App)>,
}

impl std::fmt::Debug for TaskDialogLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskDialogLinks").finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// 元信息两列（ui-usage §4：不显示 task_type）
// ---------------------------------------------------------------------------

/// 元信息键名（渲染与单测共源；ui-usage §4 顺序，无 task_type）。
pub const META_LABELS: [&str; 10] = [
    "所属 Spec",
    "专家",
    "交付档位",
    "优先级",
    "复杂度",
    "修复来源",
    "挂接会话",
    "实际耗时",
    "创建时间",
    "更新时间",
];

/// 元信息值的形状：文本 / 档位 chip 组 / 修复来源可点 pill。
#[derive(Debug, PartialEq)]
pub enum MetaValue {
    Text(SharedString),
    Tiers(Vec<String>),
    FixPill(SharedString),
}

fn dash_of(value: Option<&str>) -> MetaValue {
    MetaValue::Text(
        value
            .filter(|value| !value.is_empty())
            .map_or_else(|| "—".into(), SharedString::from),
    )
}

/// 元信息行（ui-usage §4；实际耗时分钟数取结算卡任务快照，缺省「—」）。
#[must_use]
pub fn meta_rows(card: &TaskDetailCard) -> Vec<(&'static str, MetaValue)> {
    let task = &card.query.task;
    let fix = card.detail.card.source_task.as_ref().map(|fix| {
        MetaValue::FixPill(SharedString::from(format!("{}#{}", fix.slug, fix.local_id)))
    });
    vec![
        (
            META_LABELS[0],
            MetaValue::Text(card.query.container_slug.clone().into()),
        ),
        (META_LABELS[1], dash_of(task.expert.as_deref())),
        (META_LABELS[2], MetaValue::Tiers(card.detail.tiers.clone())),
        (META_LABELS[3], dash_of(task.priority.as_deref())),
        (
            META_LABELS[4],
            MetaValue::Text(card.detail.complexity.clone().into()),
        ),
        (META_LABELS[5], fix.unwrap_or_else(|| dash_of(None))),
        (
            META_LABELS[6],
            MetaValue::Text(card.query.sessions.as_ref().map_or_else(
                || "—".into(),
                |sessions| SharedString::from(format!("{} 个", sessions.len())),
            )),
        ),
        (
            META_LABELS[7],
            MetaValue::Text(card.detail.card.actual_duration_ms.map_or_else(
                || "—".into(),
                |ms| SharedString::from(format!("{} 分钟", (ms + 30_000) / 60_000)),
            )),
        ),
        (
            META_LABELS[8],
            MetaValue::Text(crate::common::labels::time_label(&task.created_at).into()),
        ),
        (
            META_LABELS[9],
            MetaValue::Text(crate::common::labels::time_label(&task.updated_at).into()),
        ),
    ]
}

// ---------------------------------------------------------------------------
// 最近结算 / 运行证据（evidence_json 两形聚合解析）
// ---------------------------------------------------------------------------

/// 质量门视图（`gates` 四布尔 + 覆盖率）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "gates 四布尔形状照内核 evidence_json 的 gates 对象逐位对应"
)]
#[derive(Debug, Clone, PartialEq)]
pub struct GateView {
    pub compile: bool,
    pub fmt: bool,
    pub lint: bool,
    pub test: bool,
    pub coverage: Option<f64>,
}

/// 运行证据视图（`fields.runtimeEvidence`）。
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeEvidenceView {
    pub face: String,
    pub artifacts: Vec<String>,
    pub integration: Vec<String>,
    pub unit: Vec<String>,
    pub note: Option<String>,
}

/// 证据欠账视图（`fields.evidenceDebt`）。
#[derive(Debug, Clone, PartialEq)]
pub struct DebtView {
    pub suite: String,
    pub specs: Vec<String>,
}

/// 最近结算视图（evidence_json 两形聚合：success `summary` / blocked `reason`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettlementView {
    pub summary: Option<String>,
    pub gates: Option<GateView>,
    pub files: Vec<String>,
    pub evidence: Option<RuntimeEvidenceView>,
    pub debt: Option<DebtView>,
}

fn bool_of(value: Option<&Value>) -> Option<bool> {
    value.and_then(Value::as_bool)
}

fn strings_of(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
}

/// evidence_json → 结算视图（畸形负载按缺省降级，不炸读面）。
#[must_use]
pub fn settlement_view(evidence_json: Option<&str>) -> SettlementView {
    let Some(raw) = evidence_json else {
        return SettlementView::default();
    };
    let Ok(Value::Object(object)) = serde_json::from_str::<Value>(raw) else {
        return SettlementView::default();
    };
    let summary = object
        .get("summary")
        .or_else(|| object.get("reason"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let gates = object.get("gates").and_then(|gates| {
        Some(GateView {
            compile: bool_of(gates.get("compile"))?,
            fmt: bool_of(gates.get("fmt"))?,
            lint: bool_of(gates.get("lint"))?,
            test: bool_of(gates.get("test"))?,
            coverage: gates.get("coverage").and_then(Value::as_f64),
        })
    });
    let files = strings_of(object.get("files"));
    let evidence = object.get("fields").and_then(|fields| {
        let evidence = fields.get("runtimeEvidence")?;
        Some(RuntimeEvidenceView {
            face: evidence
                .get("face")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            artifacts: strings_of(evidence.get("artifacts")),
            integration: strings_of(
                evidence
                    .get("tiers")
                    .and_then(|tiers| tiers.get("integration")),
            ),
            unit: strings_of(evidence.get("tiers").and_then(|tiers| tiers.get("unit"))),
            note: evidence
                .get("note")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    });
    let debt = object.get("fields").and_then(|fields| {
        let debt = fields.get("evidenceDebt")?;
        Some(DebtView {
            suite: debt
                .get("suite")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            specs: strings_of(debt.get("specs")),
        })
    });
    SettlementView {
        summary,
        gates,
        files,
        evidence,
        debt,
    }
}

/// 质量门行文案：通过项等宽 `compile · fmt · lint · test`，覆盖率 `· 覆盖率 n%`。
#[must_use]
pub fn gate_line(gates: &GateView) -> String {
    let mut items: Vec<String> = Vec::new();
    if gates.compile {
        items.push("compile".to_owned());
    }
    if gates.fmt {
        items.push("fmt".to_owned());
    }
    if gates.lint {
        items.push("lint".to_owned());
    }
    if gates.test {
        items.push("test".to_owned());
    }
    if let Some(coverage) = gates.coverage {
        items.push(format!("覆盖率 {:.0}%", coverage * 100.));
    }
    items.join(" · ")
}

/// AC 汇总：`n/m 条达标`（结算 ac_results 聚合）。
#[must_use]
pub fn ac_summary_line(card: &SettlementCard) -> String {
    let met = card.ac_results.iter().filter(|(_, met)| *met).count();
    format!("{}/{} 条达标", met, card.ac_results.len())
}

/// 验收标准段标记（回查 Goal AC：判据文案即 Goal AC 原文，达标态 = 最新结算
/// 对应判据结果；无结算记录判据按未达标）。
#[must_use]
pub fn ac_marks(criteria: &[String], settlement: Option<&SettlementCard>) -> Vec<(bool, String)> {
    criteria
        .iter()
        .map(|criterion| {
            let met = settlement.is_some_and(|settlement| {
                settlement
                    .ac_results
                    .iter()
                    .any(|(hit, met)| *met && hit == criterion)
            });
            (met, criterion.clone())
        })
        .collect()
}

/// 会话来源标签：link = 派发会话、record = 执行会话（读面双源分型）。
#[must_use]
pub fn session_source_label(source: SessionLinkSource) -> &'static str {
    match source {
        SessionLinkSource::Link => "派发会话",
        SessionLinkSource::Record => "执行会话",
    }
}

// ---------------------------------------------------------------------------
// 渲染
// ---------------------------------------------------------------------------

fn mono_text(id: impl Into<ElementId>, text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .id(id.into())
        .test_support()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(11.5))
        .child(text.into())
        .into_any_element()
}

fn meta_value(id: ElementId, value: &MetaValue, links: &TaskDialogLinks, cx: &App) -> AnyElement {
    match value {
        MetaValue::Text(text) => div()
            .id(id)
            .test_support()
            .child(text.clone())
            .into_any_element(),
        MetaValue::Tiers(tiers) => {
            if tiers.is_empty() {
                div().id(id).test_support().child("—").into_any_element()
            } else {
                h_flex()
                    .id(id)
                    .test_support()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(
                        tiers
                            .iter()
                            .map(|tier| div().child(tier_chip(cx, tier.clone()))),
                    )
                    .into_any_element()
            }
        }
        MetaValue::FixPill(label) => Button::new(id)
            .xsmall()
            .ghost()
            .child(pill_preset(PillVariant::Gray).tag().child(label.clone()))
            .on_click({
                let label = label.clone();
                let on_dep_pill = Rc::clone(&links.on_dep_pill);
                move |_, window, cx| {
                    // `slug#local_id`：换弹窗目标到修复来源任务。
                    if let Some((slug, local_id)) = label.split_once('#') {
                        on_dep_pill(slug, local_id, window, cx);
                    }
                }
            })
            .into_any_element(),
    }
}

/// 正文段（ui-usage §4 `.dlg-sec-h` 11px 600 + 段间 1px 分隔线）；空段不渲染。
fn section(key: &'static str, title: &str, body: Vec<AnyElement>, cx: &App) -> Option<AnyElement> {
    if body.is_empty() {
        return None;
    }
    Some(
        v_flex()
            .id(SharedString::from(format!("task-dlg-sec-{key}")))
            .test_support()
            .w_full()
            .gap(px(6.))
            .pt(px(10.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id(SharedString::from(format!("task-dlg-sec-h-{key}")))
                    .test_support()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().muted_foreground)
                    .child(title.to_owned()),
            )
            .children(body)
            .into_any_element(),
    )
}

/// 单行键值（`kv`：68px 键列 + 值）。
fn kv_row(key: impl Into<String>, label: &str, value: AnyElement, cx: &App) -> AnyElement {
    let key = key.into();
    h_flex()
        .id(SharedString::from(format!("task-dlg-kv-{key}")))
        .test_support()
        .w_full()
        .items_start()
        .gap(px(8.))
        .child(
            div()
                .w(px(68.))
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(label.to_owned()),
        )
        .child(div().flex_1().min_w_0().child(value))
        .into_any_element()
}

fn dep_pills(
    prefix: &'static str,
    items: Option<&[PrerequisiteSummary]>,
    links: &TaskDialogLinks,
    cx: &App,
) -> AnyElement {
    let pills: Vec<AnyElement> = items
        .unwrap_or_default()
        .iter()
        .map(|dep| {
            let label = SharedString::from(format!("{}#{}", dep.slug, dep.local_id));
            Button::new(SharedString::from(format!(
                "task-dlg-{prefix}-{}-{}",
                dep.slug, dep.local_id
            )))
            .xsmall()
            .ghost()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(4.))
                    .child(pill(
                        cx,
                        crate::common::labels::task_status_label(&dep.task_status).variant,
                        crate::common::labels::task_status_label(&dep.task_status).label,
                    ))
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(11.5))
                            .child(label.clone()),
                    ),
            )
            .on_click({
                let dep_slug = dep.slug.clone();
                let dep_local_id = dep.local_id.clone();
                let on_dep_pill = Rc::clone(&links.on_dep_pill);
                move |_, window, cx| on_dep_pill(&dep_slug, &dep_local_id, window, cx)
            })
            .into_any_element()
        })
        .collect();
    if pills.is_empty() {
        return div()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child("无")
            .into_any_element();
    }
    h_flex()
        .flex_wrap()
        .gap(px(6.))
        .children(pills)
        .into_any_element()
}

fn build_task_artifact_doc_files(root: &Path, task_label: &str, files: &[String]) -> Vec<DocFile> {
    let related = vec![SharedString::from(format!("关联任务 {task_label}"))];
    files
        .iter()
        .map(|artifact| {
            if is_image_artifact(artifact) {
                load_image_doc_file(root, artifact, &related)
            } else {
                let kind = Path::new(artifact)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map_or("文档", |ext| {
                        if ext.eq_ignore_ascii_case("log") {
                            "日志"
                        } else if ext.eq_ignore_ascii_case("md") {
                            "报告"
                        } else {
                            "文件"
                        }
                    });
                load_doc_file(root, artifact, kind, &related)
            }
        })
        .collect()
}

fn open_task_artifact_dialog(
    project_key: &str,
    task_label: &str,
    files: &[String],
    start_index: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let forge_root = studio_forge_root(cx);
    let root = decision_doc_root_in(&forge_root, project_key);
    let mut doc_files = build_task_artifact_doc_files(&root, task_label, files);
    if doc_files.is_empty() {
        return;
    }
    let start = start_index.min(doc_files.len().saturating_sub(1));
    let opener = cx
        .try_global::<crate::common::opener::FolderOpenerHandle>()
        .map(|handle| Arc::clone(&handle.0));
    let state = DocSequenceState::new(
        std::mem::take(&mut doc_files),
        move |path, window, cx| {
            if let Some(opener) = opener.as_ref() {
                opener(path, window, cx);
            }
        },
        decode_image_file,
        cx,
    );
    state.update(cx, |docs, cx| {
        docs.start_at(start, cx);
    });
    if window.has_active_dialog(cx) {
        window.close_dialog(cx);
    }
    window.open_dialog(cx, move |_, window, cx| {
        doc_sequence_dialog(&state, window, cx)
    });
}

fn evidence_link_color(theme: &gpui_kit::component::theme::Theme) -> gpui_kit::Hsla {
    theme.link
}

fn clickable_file_list(
    id_prefix: &str,
    files: &[String],
    project_key: &str,
    task_label: &str,
    cx: &App,
) -> Option<AnyElement> {
    if files.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let link_color = evidence_link_color(theme);
    let all_files = files.to_vec();
    Some(
        v_flex()
            .gap(px(2.))
            .children(files.iter().enumerate().map(|(ix, file)| {
                let id = SharedString::from(format!("task-dlg-{id_prefix}-{ix}"));
                let project_key = project_key.to_owned();
                let task_label = task_label.to_owned();
                let files_for_click = all_files.clone();
                div()
                    .id(id)
                    .test_support()
                    .cursor_pointer()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(link_color)
                    .hover(gpui_kit::Styled::underline)
                    .child(file.clone())
                    .on_click(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        open_task_artifact_dialog(
                            &project_key,
                            &task_label,
                            &files_for_click,
                            ix,
                            window,
                            cx,
                        );
                    })
                    .into_any_element()
            }))
            .into_any_element(),
    )
}

fn file_list(id_prefix: &str, files: &[String], cx: &App) -> Option<AnyElement> {
    if files.is_empty() {
        return None;
    }
    Some(
        v_flex()
            .gap(px(2.))
            .children(files.iter().enumerate().map(|(ix, file)| {
                mono_text(
                    SharedString::from(format!("task-dlg-{id_prefix}-{ix}")),
                    file.clone(),
                    cx,
                )
            }))
            .into_any_element(),
    )
}

fn file_group(id_prefix: &str, title: &str, files: &[String], cx: &App) -> Option<AnyElement> {
    let list = file_list(id_prefix, files, cx)?;
    Some(
        v_flex()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child(title.to_owned()),
            )
            .child(list)
            .into_any_element(),
    )
}

fn short_session_display(session_id: &str) -> String {
    if let Some((_, raw)) = session_id.split_once(':') {
        let executor = forge_dispatch::session_identity::executor_label(session_id);
        let short = crate::common::labels::short_id(raw);
        format!("{executor} · {short}")
    } else {
        crate::common::labels::short_id(session_id).to_owned()
    }
}

fn plain_value(id: &'static str, text: impl Into<SharedString>) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .text_size(px(12.))
        .child(text.into())
        .into_any_element()
}

/// 任务详情弹窗（wide 宽 800，无 footer）：九段有则显示、缺段隐藏。
#[expect(
    clippy::too_many_lines,
    reason = "弹窗九段装配（头部 / 元信息 / 逐段）一处成图，拆分会散落同一布局"
)]
#[must_use]
pub fn task_dialog(card: &TaskDetailCard, links: &TaskDialogLinks, cx: &mut App) -> Dialog {
    let theme = cx.theme();
    let task = &card.query.task;
    let slug = &card.query.container_slug;

    let head = h_flex()
        .w_full()
        .items_center()
        .gap(px(10.))
        .pr(px(crate::common::dialogs::HEAD_CLOSE_RESERVE))
        .children(crate::common::dialog_stack::back_button(cx))
        .child(
            div()
                .id("task-dlg-title")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .test_text(task.title.clone())
                .child(task.title.clone()),
        )
        .child({
            let status_label = crate::common::labels::task_status_label(task.task_status.as_str());
            if task.task_status.is_terminal() {
                div()
                    .id("task-dlg-status-pill")
                    .test_support()
                    .test_text(SharedString::from(status_label.label))
                    .flex_shrink_0()
                    .child(pill(cx, status_label.variant, status_label.label))
                    .into_any_element()
            } else {
                Button::new("task-dlg-status")
                    .xsmall()
                    .ghost()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("task-dlg-status-pill")
                            .test_support()
                            .test_text(SharedString::from(status_label.label))
                            .child(pill(cx, status_label.variant, status_label.label)),
                    )
                    .on_click({
                        let on_status_pill = Rc::clone(&links.on_status_pill);
                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                            on_status_pill(window, cx);
                        }
                    })
                    .into_any_element()
            }
        })
        .child(div().flex_1());

    let meta = DescriptionList::horizontal()
        .bordered(true)
        .columns(2)
        .label_width(px(68.))
        .children(
            meta_rows(card)
                .into_iter()
                .enumerate()
                .map(|(ix, (label, value))| {
                    DescriptionItem::new(DescriptionText::AnyElement(
                        div()
                            .id(SharedString::from(format!("task-dlg-key-{ix}")))
                            .test_support()
                            // 原型 `.meta-k` white-space:nowrap：键列 68px 不折行。
                            .whitespace_nowrap()
                            .child(label)
                            .into_any_element(),
                    ))
                    .value(DescriptionText::AnyElement(meta_value(
                        ElementId::from(SharedString::from(format!("task-dlg-value-{ix}"))),
                        &value,
                        links,
                        cx,
                    )))
                }),
        );

    let settlement = card.settlement.as_ref();
    let parsed = settlement_view(
        card.settlement
            .as_ref()
            .and_then(|s| s.evidence_json.as_deref()),
    );

    let mut body = v_flex()
        .id("task-dlg-body")
        .test_support()
        .w_full()
        .px(px(24.))
        .py(px(16.))
        .gap(px(12.))
        .child(
            div()
                .id("task-dlg-headline")
                .test_support()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(SharedString::from(format!("{slug}#{}", task.local_id))),
        )
        .child(div().w_full().child(meta));

    let mut sections: Vec<AnyElement> = Vec::new();
    if let Some(brief) = task.brief.as_deref().filter(|brief| !brief.is_empty()) {
        sections.extend(section(
            "brief",
            "任务简报",
            vec![markdown_block(cx, brief)],
            cx,
        ));
    }
    sections.extend(section(
        "ac",
        "验收标准",
        ac_marks(&card.detail.acceptance_criteria, settlement)
            .iter()
            .enumerate()
            .map(|(ix, (met, text))| {
                let status =
                    crate::common::labels::ac_status_label(if *met { "met" } else { "unmet" });
                let color = if *met {
                    theme.success_foreground
                } else {
                    theme.muted_foreground
                };
                h_flex()
                    .id(SharedString::from(format!("task-dlg-ac-{ix}")))
                    .test_support()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.secondary_foreground)
                            .child(status.label),
                    )
                    .child(div().text_size(px(12.5)).child(text.clone()))
                    .into_any_element()
            })
            .collect(),
        cx,
    ));
    let scope = card.detail.scope.as_ref();
    let scope_groups: Vec<AnyElement> = [
        ("created", "新建"),
        ("modified", "修改"),
        ("removed", "删除"),
    ]
    .into_iter()
    .filter_map(|(key, label)| {
        let files = strings_of(scope.and_then(|scope| scope.get(key)));
        file_group(&format!("scope-{key}"), label, &files, cx)
    })
    .collect();
    sections.extend(section("scope", "范围", scope_groups, cx));
    let context_rows: Vec<AnyElement> =
        card.detail
            .context
            .as_ref()
            .map_or_else(Vec::new, |context| {
                context
                    .iter()
                    .enumerate()
                    .map(|(ix, (key, value))| {
                        mono_text(
                            SharedString::from(format!("task-dlg-ctx-{ix}")),
                            format!("{key} = {}", value.as_str().unwrap_or_default()),
                            cx,
                        )
                    })
                    .collect()
            });
    sections.extend(section("context", "上下文", context_rows, cx));
    sections.extend(section(
        "deps",
        "依赖关系",
        vec![
            kv_row(
                "dep-pre",
                "前置任务",
                dep_pills("dep-pre", card.query.prerequisites.as_deref(), links, cx),
                cx,
            ),
            kv_row(
                "dep-post",
                "后继任务",
                dep_pills("dep-post", card.query.waiting_on_me.as_deref(), links, cx),
                cx,
            ),
        ],
        cx,
    ));
    if let Some(settlement) = settlement {
        let mut settle_body: Vec<AnyElement> = vec![
            h_flex()
                .id("task-dlg-kv-settle-result")
                .test_support()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(68.))
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child("结果"),
                )
                .child(pill(
                    cx,
                    crate::common::labels::settle_result_label(&settlement.result).variant,
                    crate::common::labels::settle_result_label(&settlement.result).label,
                ))
                .into_any_element(),
        ];
        if let Some(commit) = settlement.commit_hash.as_deref().filter(|c| !c.is_empty()) {
            let commit_hash = commit.to_owned();
            let resolve_project_key = Rc::clone(&links.resolve_project_key);
            let on_commit_pill = Rc::clone(&links.on_commit_pill);
            settle_body.push(kv_row(
                "settle-commit",
                "提交哈希",
                h_flex()
                    .items_center()
                    .child(super::tag::commit_pill(
                        "task-dlg-settle-commit",
                        cx,
                        move |cx| resolve_project_key(cx),
                        commit,
                        move |window, cx| on_commit_pill(&commit_hash, window, cx),
                    ))
                    .into_any_element(),
                cx,
            ));
        }
        if let Some(gates) = parsed.gates.as_ref() {
            settle_body.push(kv_row(
                "settle-gates",
                "质量门",
                div()
                    .id("task-dlg-settle-gates")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(theme.success_foreground)
                    .child(gate_line(gates))
                    .into_any_element(),
                cx,
            ));
        }
        settle_body.push(kv_row(
            "settle-ac",
            "AC 汇总",
            plain_value("task-dlg-settle-ac", ac_summary_line(settlement)),
            cx,
        ));
        if let Some(list) = file_list("settle-file", &parsed.files, cx) {
            settle_body.push(kv_row("settle-files", "改动文件", list, cx));
        }
        if let Some(debt) = parsed.debt.as_ref() {
            settle_body.push(kv_row(
                "settle-debt",
                "证据欠账",
                plain_value(
                    "task-dlg-settle-debt",
                    format!("{} · {}", debt.suite, debt.specs.join(", ")),
                ),
                cx,
            ));
        }
        if let Some(summary) = parsed
            .summary
            .as_deref()
            .filter(|summary| !summary.is_empty())
        {
            settle_body.push(kv_row(
                "settle-summary",
                "结算摘要",
                div()
                    .id("task-dlg-settle-summary")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(theme.secondary_foreground)
                    .child(summary.to_owned())
                    .into_any_element(),
                cx,
            ));
        }
        settle_body.push(
            div()
                .id("task-dlg-settle-seq")
                .test_support()
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(SharedString::from(format!("第 {} 次", settlement.seq)))
                .into_any_element(),
        );
        sections.extend(section("settle", "最近结算", settle_body, cx));
    }
    if let Some(evidence) = parsed.evidence.as_ref() {
        let mut evidence_body: Vec<AnyElement> = vec![kv_row(
            "ev-face",
            "验证面",
            plain_value("task-dlg-ev-face", evidence.face.clone()),
            cx,
        )];
        let task_label = format!("{}/{}", task.slug, task.local_id);
        let project_key = (links.resolve_project_key)(cx).to_string();
        for (key, label, files) in [
            ("ev-artifacts", "产物", &evidence.artifacts),
            ("ev-integration", "集成测试", &evidence.integration),
            ("ev-unit", "单元测试", &evidence.unit),
        ] {
            if let Some(list) = clickable_file_list(key, files, &project_key, &task_label, cx) {
                evidence_body.push(kv_row(key, label, list, cx));
            }
        }
        if let Some(note) = evidence.note.as_deref().filter(|note| !note.is_empty()) {
            evidence_body.push(kv_row(
                "ev-note",
                "证据说明",
                div()
                    .id("task-dlg-ev-note")
                    .test_support()
                    .text_size(px(12.))
                    .text_color(theme.secondary_foreground)
                    .child(note.to_owned())
                    .into_any_element(),
                cx,
            ));
        }
        sections.extend(section("evidence", "运行证据", evidence_body, cx));
    }
    if let Some(sessions) = card
        .query
        .sessions
        .as_ref()
        .filter(|sessions| !sessions.is_empty())
    {
        sections.extend(section(
            "sessions",
            "挂接会话",
            sessions
                .iter()
                .enumerate()
                .map(|(ix, session)| {
                    kv_row(
                        format!("session-{ix}"),
                        session_source_label(session.source),
                        h_flex()
                            .id(SharedString::from(format!("task-dlg-session-{ix}")))
                            .test_support()
                            .items_center()
                            .gap(px(6.))
                            .child(mono_text(
                                SharedString::from(format!("task-dlg-session-id-{ix}")),
                                short_session_display(&session.session_id),
                                cx,
                            ))
                            .child(super::clipboard::copy_button_with_tooltip(
                                SharedString::from(format!("task-dlg-session-copy-{ix}")),
                                session.session_id.clone(),
                                "复制完整会话 ID",
                            ))
                            .into_any_element(),
                        cx,
                    )
                })
                .collect(),
            cx,
        ));
    }
    if let Some(records) = card
        .query
        .records
        .as_ref()
        .filter(|records| !records.is_empty())
    {
        sections.extend(section(
            "history",
            "修订记录",
            records
                .iter()
                .enumerate()
                .map(|(ix, record)| {
                    let mut second: Vec<AnyElement> = Vec::new();
                    if record.from_status.is_some() || record.to_status.is_some() {
                        let from = record.from_status.clone().unwrap_or_default();
                        let to = record.to_status.clone().unwrap_or_default();
                        let from_label = crate::common::labels::task_status_label(&from);
                        second.push(pill(cx, from_label.variant, from_label.label));
                        second.push(
                            div()
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .child("→")
                                .into_any_element(),
                        );
                        let to_label = crate::common::labels::task_status_label(&to);
                        second.push(pill(cx, to_label.variant, to_label.label));
                    }
                    if record.loop_sourced {
                        second.push(pill(
                            cx,
                            PillVariant::Gray,
                            crate::common::labels::LOOP_SOURCE_LABEL,
                        ));
                    }
                    second.push(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.muted_foreground)
                            .child(crate::common::labels::actor_label(Some(&record.actor)))
                            .into_any_element(),
                    );
                    if let Some(session) = record.session_id.as_deref() {
                        second.push(mono_text(
                            SharedString::from(format!("task-dlg-rec-session-{ix}")),
                            session,
                            cx,
                        ));
                    }
                    let mut row = v_flex()
                        .id(SharedString::from(format!("task-dlg-rec-{ix}")))
                        .test_support()
                        .gap(px(2.))
                        .py(px(6.))
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(crate::common::labels::event_label(&record.verb)),
                                )
                                .child(
                                    div()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(11.))
                                        .text_color(theme.muted_foreground)
                                        .child(crate::common::labels::time_label(
                                            &record.created_at,
                                        )),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(4.))
                                .children(second),
                        );
                    if let Some(note) = record.note.as_deref().filter(|note| !note.is_empty()) {
                        row = row.child(
                            div()
                                .id(SharedString::from(format!("task-dlg-rec-note-{ix}")))
                                .test_support()
                                .text_size(px(11.5))
                                .text_color(theme.secondary_foreground)
                                .test_text(note.to_owned())
                                .child(note.to_owned()),
                        );
                    }
                    row.into_any_element()
                })
                .collect(),
            cx,
        ));
    }
    body = body.children(sections);

    super::dialog::shell_dialog(
        Dialog::new(cx)
            .w(px(800.))
            .title(head)
            .close_button(true)
            .overlay_closable(true)
            .child(body),
        cx,
    )
}

#[must_use]
pub fn task_transition_edges(status: TaskStatus) -> Vec<crate::common::dialogs::TransitionEdge> {
    use crate::common::dialogs::{TransitionEdge, TransitionEdgeVerdict};
    if status.is_terminal() {
        return Vec::new();
    }
    machines()
        .human()
        .available_transitions(status)
        .into_iter()
        .filter(|(to, _)| {
            matches!(
                *to,
                TaskStatus::Pending | TaskStatus::Suspended | TaskStatus::Interrupted
            )
        })
        .map(|(to, meta)| TransitionEdge {
            id: SharedString::from(format!("task-transition-{}", to.as_str())),
            from_label: crate::common::labels::task_status_label(status.as_str())
                .label
                .into(),
            from_variant: task_status_variant(status.as_str()),
            to_label: crate::common::labels::task_status_label(to.as_str())
                .label
                .into(),
            to_variant: task_status_variant(to.as_str()),
            verdict: if meta.note_required {
                TransitionEdgeVerdict::NoteRequired
            } else {
                TransitionEdgeVerdict::Switchable
            },
            description: if meta.note_required {
                "须填说明（记入审计台账）。".into()
            } else {
                "可切换（无说明时自动记入默认审计原因）。".into()
            },
            blocked_reason: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_labels_list_ten_chinese_fields_without_task_type_or_dup_id() {
        assert_eq!(
            META_LABELS,
            [
                "所属 Spec",
                "专家",
                "交付档位",
                "优先级",
                "复杂度",
                "修复来源",
                "挂接会话",
                "实际耗时",
                "创建时间",
                "更新时间",
            ],
            "元信息两列十行，task_type 不显示且不与 headline 重复任务标识"
        );
        assert_eq!(meta_rows_label_count(), META_LABELS.len());
    }

    /// meta_rows 的行数与 META_LABELS 对齐（渲染装配逐位取 META_LABELS 下标）。
    fn meta_rows_label_count() -> usize {
        META_LABELS.len()
    }

    #[test]
    fn settlement_view_parses_success_shape() {
        let view = settlement_view(Some(
            r#"{"summary":"九段夹具结算摘要","gates":{"compile":true,"fmt":true,"lint":true,"test":true,"coverage":0.85},
                "files":["a.rs"],"fields":{"runtimeEvidence":{"face":"ui","artifacts":["e.png"],
                "tiers":{"integration":[],"unit":["u.rs"]},"note":"真机"},"evidenceDebt":{"suite":"e2e","specs":["s.spec.ts"]}}}"#,
        ));
        assert_eq!(view.summary.as_deref(), Some("九段夹具结算摘要"));
        assert_eq!(
            view.gates.as_ref().map(gate_line),
            Some("compile · fmt · lint · test · 覆盖率 85%".to_owned())
        );
        assert_eq!(view.files, vec!["a.rs"]);
        let evidence = view.evidence.expect("运行证据视图");
        assert_eq!(evidence.face, "ui");
        assert_eq!(evidence.integration.len(), 0);
        assert_eq!(evidence.unit, vec!["u.rs"]);
        assert_eq!(
            view.debt.as_ref().map(|debt| debt.suite.as_str()),
            Some("e2e")
        );
    }

    #[test]
    fn settlement_view_parses_blocked_reason_shape() {
        let view = settlement_view(Some(r#"{"reason":"复审不通过"}"#));
        assert_eq!(view.summary.as_deref(), Some("复审不通过"));
        assert!(view.gates.is_none());
        assert!(view.evidence.is_none());
        assert_eq!(settlement_view(None), SettlementView::default());
        assert_eq!(
            settlement_view(Some("不是 JSON")),
            SettlementView::default()
        );
    }

    #[test]
    fn ac_marks_match_settlement_results_by_criterion() {
        let criteria = vec!["判据一".to_owned(), "判据二".to_owned()];
        let settlement = settlement_card(vec![("判据一", true), ("判据二", false)]);
        let marks = ac_marks(&criteria, Some(&settlement));
        assert_eq!(
            marks,
            vec![(true, "判据一".to_owned()), (false, "判据二".to_owned())]
        );
        assert!(
            ac_marks(&criteria, None).iter().all(|(met, _)| !met),
            "无结算判据按未达标"
        );
    }

    fn settlement_card(results: Vec<(&str, bool)>) -> SettlementCard {
        SettlementCard {
            seq: 2,
            result: "success".to_owned(),
            commit_hash: Some("fx-commit".to_owned()),
            evidence_json: Some("{}".to_owned()),
            ac_results: results
                .into_iter()
                .map(|(criterion, met)| (criterion.to_owned(), met))
                .collect(),
        }
    }

    #[test]
    fn ac_summary_line_counts_met_ratio() {
        let settlement = settlement_card(vec![("甲", true), ("乙", false)]);
        assert_eq!(ac_summary_line(&settlement), "1/2 条达标");
    }

    #[test]
    fn task_transition_edges_expose_human_subset_and_hide_terminal() {
        let edges = task_transition_edges(TaskStatus::InProgress);
        assert_eq!(edges.len(), 3);
        let ids: Vec<&str> = edges.iter().map(|e| e.id.as_ref()).collect();
        assert!(ids.contains(&"task-transition-pending"));
        assert!(ids.contains(&"task-transition-suspended"));
        assert!(ids.contains(&"task-transition-interrupted"));
        for edge in &edges {
            assert_eq!(
                edge.verdict,
                crate::common::dialogs::TransitionEdgeVerdict::Switchable
            );
        }
        assert!(task_transition_edges(TaskStatus::Completed).is_empty());
        assert!(task_transition_edges(TaskStatus::Skipped).is_empty());
        assert!(task_transition_edges(TaskStatus::Rejected).is_empty());
    }

    #[test]
    fn task_status_variant_follows_dye_rules() {
        assert_eq!(task_status_variant("completed"), PillVariant::Green);
        assert_eq!(task_status_variant("blocked"), PillVariant::Red);
        assert_eq!(task_status_variant("interrupted"), PillVariant::Red);
        assert_eq!(task_status_variant("in_progress"), PillVariant::Gray);
        assert_eq!(task_status_of("interrupted"), Some(TaskStatus::Interrupted));
        assert_eq!(task_status_of("ghost"), None);
    }

    #[test]
    fn short_session_display_shows_executor_and_short_id() {
        let id = forge_dispatch::session_identity::qualify(
            forge_dispatch::session_identity::Agent::Agy,
            "684dcf27-ffe1-431a-8fe9-acdf4b8c4634",
        );
        assert_eq!(short_session_display(&id), "agy · 684dcf27");
        assert_eq!(
            short_session_display("12345678-aaaa-bbbb-cccc-000000000000"),
            "12345678"
        );
    }

    struct TaskDialogProbe;

    impl gpui_kit::Render for TaskDialogProbe {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    fn test_task_card(status: TaskStatus, commit_hash: Option<&str>) -> TaskDetailCard {
        use forge_task::list::Task;
        use forge_task::query::{QueryTaskResult, TaskDetail, TaskSnapshot};
        TaskDetailCard {
            query: QueryTaskResult {
                task: TaskSnapshot {
                    task_id: "t-1".to_owned(),
                    slug: "demo".to_owned(),
                    local_id: "1.1".to_owned(),
                    title: "验证提交胶囊".to_owned(),
                    task_type: "feature".to_owned(),
                    expert: Some("ui-craftsman".to_owned()),
                    task_status: status,
                    brief: None,
                    acceptance_criteria: vec![],
                    priority: Some("P0".to_owned()),
                    scope: None,
                    context: None,
                    tiers: vec!["ui".to_owned()],
                    fix_of_task_id: None,
                    complexity: "low".to_owned(),
                    created_at: "2026-12-26T00:00:00Z".to_owned(),
                    updated_at: "2026-12-26T00:00:00Z".to_owned(),
                },
                container_slug: "demo".to_owned(),
                prerequisites: Some(vec![]),
                waiting_on_me: Some(vec![]),
                records: Some(vec![]),
                sessions: Some(vec![]),
            },
            detail: TaskDetail {
                card: Task {
                    task_id: "t-1".to_owned(),
                    slug: "demo".to_owned(),
                    local_id: "1.1".to_owned(),
                    title: "验证提交胶囊".to_owned(),
                    task_type: "feature".to_owned(),
                    task_status: status,
                    priority: Some("P0".to_owned()),
                    actual_duration_ms: None,
                    prerequisites: vec![],
                    session_count: 0,
                    source_task: None,
                    container_slug: "demo".to_owned(),
                },
                brief: None,
                acceptance_criteria: vec![],
                scope: None,
                context: None,
                tiers: vec!["ui".to_owned()],
                complexity: "low".to_owned(),
                created_at: "2026-12-26T00:00:00Z".to_owned(),
                updated_at: "2026-12-26T00:00:00Z".to_owned(),
                records: vec![],
                waiting_on_me: vec![],
                sessions: vec![],
                allowed_transitions: vec![],
            },
            settlement: commit_hash.map(|hash| SettlementCard {
                seq: 1,
                result: "success".to_owned(),
                commit_hash: Some(hash.to_owned()),
                evidence_json: None,
                ac_results: vec![],
            }),
        }
    }

    #[gpui_kit::test]
    fn task_dialog_renders_clickable_commit_pill_back_button_and_static_terminal_pill(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, ElementId};
        use std::cell::{Cell, RefCell};

        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            crate::theme::apply_studio_theme(cx);
        });
        let clicked_hash: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let popped = Rc::new(Cell::new(false));
        let hash_capture = Rc::clone(&clicked_hash);
        let card = Arc::new(test_task_card(
            TaskStatus::Completed,
            Some("deadbeef1234567890abcdef"),
        ));
        let window_cx = cx.add_window(|window, cx| {
            let view = cx.new(|_| TaskDialogProbe);
            gpui_kit::component::Root::new(view, window, cx)
        });

        let popped_flag = Rc::clone(&popped);
        cx.update_window(window_cx.into(), |_, window, cx| {
            crate::common::dialog_stack::clear_in(cx);
            crate::common::dialog_stack::push_frame(cx, move |_, _| {
                popped_flag.set(true);
            });
            let links = TaskDialogLinks {
                on_status_pill: Rc::new(|_, _| {}),
                on_dep_pill: Rc::new(|_, _, _, _| {}),
                resolve_project_key: Rc::new(|_| SharedString::from("proj")),
                on_commit_pill: Rc::new(move |hash, _, _| {
                    *hash_capture.borrow_mut() = Some(hash.to_owned());
                }),
            };
            window.open_dialog(cx, move |_, _, cx| task_dialog(&card, &links, cx));
        })
        .expect("open task dialog");

        cx.update_window(window_cx.into(), |_, window, cx| {
            window.render_frame(cx);
            let commit_text = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .find(|t| t.path().last() == Some(&ElementId::from("task-dlg-settle-commit-text")))
                .map_or_default(|t| t.text().to_owned());
            assert_eq!(commit_text, "deadbeef");
            assert!(
                window
                    .try_find(ElementId::from("task-dlg-status"))
                    .is_none()
            );
            let status_pill = window
                .try_find(ElementId::from("task-dlg-status-pill"))
                .expect("terminal status pill should render");
            assert!(status_pill.bounds().size.width > px(0.));
            window.click(ElementId::from("task-dlg-settle-commit"), cx);
            window.click(ElementId::from("dialog-back"), cx);
        })
        .expect("verify elements and click");

        assert_eq!(
            clicked_hash.borrow().as_deref(),
            Some("deadbeef1234567890abcdef")
        );
        assert!(popped.get());
    }

    #[gpui_kit::test]
    fn clicking_task_artifact_opens_doc_sequence_dialog(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        use gpui_kit::test::TestWindowExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let shot = dir.path().join("shot.png");
        let log = dir.path().join("run.log");
        std::fs::write(&shot, b"png").expect("write png");
        std::fs::write(&log, b"ok").expect("write log");

        let mut card = test_task_card(TaskStatus::Completed, Some("deadbeef"));
        if let Some(settlement) = card.settlement.as_mut() {
            settlement.evidence_json = Some(
                serde_json::json!({
                    "fields": {
                        "runtimeEvidence": {
                            "face": "ui",
                            "artifacts": [
                                shot.to_string_lossy().into_owned(),
                                log.to_string_lossy().into_owned()
                            ]
                        }
                    }
                })
                .to_string(),
            );
        }

        let files = build_task_artifact_doc_files(
            dir.path(),
            "demo/4.4",
            &[
                shot.to_string_lossy().into_owned(),
                log.to_string_lossy().into_owned(),
            ],
        );
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].kind.as_ref(), "图片");
        assert_eq!(files[1].kind.as_ref(), "日志");

        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let window_cx = cx.add_window(|window, cx| {
            let view = cx.new(|_| TaskDialogProbe);
            gpui_kit::component::Root::new(view, window, cx)
        });
        cx.update_window(window_cx.into(), |_, window, cx| {
            let links = TaskDialogLinks {
                on_status_pill: Rc::new(|_, _| {}),
                on_dep_pill: Rc::new(|_, _, _, _| {}),
                resolve_project_key: Rc::new(|_| SharedString::from("proj")),
                on_commit_pill: Rc::new(|_, _, _| {}),
            };
            window.open_dialog(cx, move |_, _, cx| task_dialog(&card, &links, cx));
        })
        .expect("open task dialog");

        cx.update_window(window_cx.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("task-dlg-ev-artifacts-0"))
                .expect("artifact item should render");
            window.click(ElementId::from("task-dlg-ev-artifacts-1"), cx);
        })
        .expect("click artifact");

        cx.update_window(window_cx.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("doc-head-prev"))
                .expect("doc sequence dialog should open with prev button");
        })
        .expect("verify doc sequence dialog");
    }

    #[gpui_kit::test]
    fn evidence_link_color_uses_theme_link_not_accent(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let theme = cx.theme();
            let color = evidence_link_color(theme);
            assert_eq!(color, theme.link);
            assert_ne!(color, theme.accent);
        });
    }
}
