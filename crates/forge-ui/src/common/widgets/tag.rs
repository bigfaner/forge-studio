use crate::{soft_accent, soft_red};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px,
};

fn tagged(id: SharedString, tag: Tag) -> AnyElement {
    div()
        .id(ElementId::Name(id))
        .test_support()
        .flex_shrink_0()
        .child(tag)
        .into_any_element()
}

/// 条目在某个 Agent 上的安装状态；渲染语义自持，不依赖内核类型。
/// 内核状态由页面侧经 `From` 一次映射进来（common/ 只依赖 gpui-kit）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryStatus {
    Installed,
    Missing,
    Stale,
    PendingUninstall,
    Foreign,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagPreset {
    Secondary,
    SecondaryOutline,
    Success,
    Warning,
    Danger,
    Accent,
}

impl TagPreset {
    #[must_use]
    pub fn tag(self) -> Tag {
        let tag = match self {
            Self::Secondary => Tag::secondary(),
            Self::SecondaryOutline => Tag::secondary().outline(),
            Self::Success => Tag::success(),
            Self::Warning => Tag::warning(),
            Self::Danger => {
                let red = soft_red();
                Tag::custom(red.bg, red.text, red.border)
            }
            Self::Accent => {
                let accent = soft_accent();
                Tag::custom(accent.bg, accent.text, accent.border)
            }
        };
        tag.small().rounded_full()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniBadgeState {
    Default,
    Synced,
    Warn,
}

#[must_use]
pub fn mini_badge_preset(state: MiniBadgeState) -> TagPreset {
    match state {
        MiniBadgeState::Default => TagPreset::SecondaryOutline,
        MiniBadgeState::Synced => TagPreset::Success,
        MiniBadgeState::Warn => TagPreset::Warning,
    }
}

#[must_use]
pub fn mini_badge(_cx: &App, state: MiniBadgeState, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    tagged(
        SharedString::from(format!("tag-{text}")),
        mini_badge_preset(state).tag().child(text),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillVariant {
    Default,
    Green,
    Amber,
    Red,
    Accent,
    Gray,
}

#[must_use]
pub fn pill_preset(variant: PillVariant) -> TagPreset {
    match variant {
        PillVariant::Default => TagPreset::Secondary,
        PillVariant::Green => TagPreset::Success,
        PillVariant::Amber => TagPreset::Warning,
        PillVariant::Red => TagPreset::Danger,
        PillVariant::Accent => TagPreset::Accent,
        PillVariant::Gray => TagPreset::SecondaryOutline,
    }
}

#[must_use]
pub fn pill(_cx: &App, variant: PillVariant, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    tagged(
        SharedString::from(format!("tag-{text}")),
        pill_preset(variant).tag().child(text),
    )
}

/// 提交 pill（studio-commit-detail ui-usage §1）：named_pill(Gray) 等宽形态
/// 外包 `Button::xsmall().ghost()`，文本取完整哈希前 8 位，悬停 tooltip 显示
/// 完整哈希；点击经回调上抛「打开提交详情」请求——回调经参数注入，
/// common/ 不接页面类型（forge-ui-page-no-cross-import）。
#[must_use]
pub fn commit_pill(
    id: impl Into<SharedString>,
    cx: &App,
    full_hash: impl Into<SharedString>,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let full_hash = full_hash.into();
    let id = id.into();
    let text_id = SharedString::from(format!("{id}-text"));
    let short = full_hash[..full_hash.len().min(8)].to_owned();
    Button::new(id)
        .xsmall()
        .ghost()
        .child(
            pill_preset(PillVariant::Gray).tag().child(
                div()
                    .id(text_id)
                    .test_support()
                    .test_text(short.clone())
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(11.))
                    .child(short),
            ),
        )
        .tooltip(full_hash)
        .on_click(move |_, window, cx| on_open(window, cx))
        .into_any_element()
}

#[derive(Clone, Copy, Debug)]
pub struct InstallBadge {
    pub agent: &'static str,
    pub installed: bool,
}

#[must_use]
pub fn install_badges(cx: &App, badges: &[InstallBadge]) -> impl IntoElement {
    h_flex().gap_1().children(badges.iter().map(|badge| {
        let state = if badge.installed {
            MiniBadgeState::Synced
        } else {
            MiniBadgeState::Default
        };
        mini_badge(cx, state, badge.agent)
    }))
}

#[must_use]
pub fn status_word(status: EntryStatus) -> &'static str {
    match status {
        EntryStatus::Installed => "已装",
        EntryStatus::Missing => "未装",
        EntryStatus::Stale => "待更新",
        EntryStatus::PendingUninstall => "待卸载",
        EntryStatus::Foreign => crate::common::labels::ENTRY_FOREIGN_LABEL,
        EntryStatus::Unknown => "未知",
    }
}

#[must_use]
pub fn status_tag_preset(status: EntryStatus) -> TagPreset {
    match status {
        EntryStatus::Installed => TagPreset::Success,
        EntryStatus::Missing => TagPreset::Secondary,
        EntryStatus::Stale | EntryStatus::PendingUninstall => TagPreset::Warning,
        EntryStatus::Foreign | EntryStatus::Unknown => TagPreset::SecondaryOutline,
    }
}

#[must_use]
pub fn status_pill_variant(status: EntryStatus) -> PillVariant {
    match status {
        EntryStatus::Installed => PillVariant::Green,
        EntryStatus::Missing => PillVariant::Default,
        EntryStatus::Stale | EntryStatus::PendingUninstall => PillVariant::Amber,
        EntryStatus::Foreign | EntryStatus::Unknown => PillVariant::Gray,
    }
}

#[must_use]
pub fn status_tag(_cx: &App, status: EntryStatus, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    tagged(
        SharedString::from(format!("tag-{text}")),
        status_tag_preset(status).tag().child(text),
    )
}

#[must_use]
pub fn status_badges(cx: &App, agents: &[&'static str], statuses: &[EntryStatus]) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            mini_badge(cx, status_mini_state(*status), status_text(agent, *status))
        }))
        .into_any_element()
}

#[must_use]
pub fn status_pills(cx: &App, agents: &[&'static str], statuses: &[EntryStatus]) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            pill(
                cx,
                status_pill_variant(*status),
                status_text(agent, *status),
            )
        }))
        .into_any_element()
}

fn status_text(agent: &'static str, status: EntryStatus) -> SharedString {
    format!("{agent} {}", status_word(status)).into()
}

#[must_use]
fn status_mini_state(status: EntryStatus) -> MiniBadgeState {
    match status {
        EntryStatus::Installed => MiniBadgeState::Synced,
        EntryStatus::Stale | EntryStatus::PendingUninstall => MiniBadgeState::Warn,
        _ => MiniBadgeState::Default,
    }
}

/// 「用户级」徽标（capability-scope design §3.3）：项目级未装而用户级已装时，
/// 项目级口径下用此徽标替代状态字。SecondaryOutline 同款，灰点加描边。
#[must_use]
pub fn user_badge(cx: &App) -> AnyElement {
    let dot = div()
        .size(px(6.))
        .rounded_full()
        .bg(cx.theme().secondary_foreground)
        .border_1()
        .border_color(cx.theme().secondary);
    div()
        .id(ElementId::Name("tag-user-scope".into()))
        .test_support()
        .flex_shrink_0()
        .tooltip(move |window, cx| {
            Tooltip::new("当前项目未单独安装，使用用户级那一份").build(window, cx)
        })
        .child(
            TagPreset::SecondaryOutline
                .tag()
                .child(h_flex().gap_1().child(dot).child("用户级")),
        )
        .into_any_element()
}

#[must_use]
pub fn image_format(path: &std::path::Path) -> Option<gpui_kit::ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(gpui_kit::ImageFormat::Png),
        "jpg" | "jpeg" => Some(gpui_kit::ImageFormat::Jpeg),
        "gif" => Some(gpui_kit::ImageFormat::Gif),
        "svg" => Some(gpui_kit::ImageFormat::Svg),
        "webp" => Some(gpui_kit::ImageFormat::Webp),
        "bmp" => Some(gpui_kit::ImageFormat::Bmp),
        _ => None,
    }
}

/// 证据产物是否图片（chip 前缀 ▣）：png / jpg / jpeg / gif / svg / webp / bmp。
#[must_use]
pub fn is_image_artifact(name: &str) -> bool {
    image_format(std::path::Path::new(name)).is_some()
}

/// 档位 chip（`.tier-chip`）：outline 等宽 11px（ui-usage §3.7 右栏盒①，多枚）。
#[must_use]
pub fn tier_chip(cx: &App, text: impl Into<SharedString>) -> Tag {
    let text = text.into();
    Tag::secondary().outline().rounded(px(5.)).child(
        div()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(11.))
            .child(text),
    )
}

/// 证据 chip（`.chip-file`）：outline 圆角 5 等宽 11px，前缀按扩展名
/// （▣ 图片 / ⌁ 其余）。可点时由调用方用 `Button::ghost().child(chip)` 包裹。
#[must_use]
pub fn chip_file(cx: &App, name: impl Into<SharedString>) -> Tag {
    let name = name.into();
    let prefix = if is_image_artifact(&name) {
        "▣ "
    } else {
        "⌁ "
    };
    Tag::secondary().outline().rounded(px(5.)).child(
        div()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(px(11.))
            .child(format!("{prefix}{name}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_words_carry_state_semantics() {
        assert_eq!(status_word(EntryStatus::Installed), "已装");
        assert_eq!(status_word(EntryStatus::Missing), "未装");
        assert_eq!(status_word(EntryStatus::Stale), "待更新");
        assert_eq!(status_word(EntryStatus::PendingUninstall), "待卸载");
        assert_eq!(status_word(EntryStatus::Foreign), "被手改");
        assert_eq!(status_word(EntryStatus::Unknown), "未知");
    }

    #[test]
    fn status_tag_variants_follow_color_discipline() {
        assert_eq!(
            status_tag_preset(EntryStatus::Installed),
            TagPreset::Success
        );
        assert_eq!(
            status_tag_preset(EntryStatus::Missing),
            TagPreset::Secondary
        );
        assert_eq!(status_tag_preset(EntryStatus::Stale), TagPreset::Warning);
        assert_eq!(
            status_tag_preset(EntryStatus::PendingUninstall),
            TagPreset::Warning
        );
        assert_eq!(
            status_tag_preset(EntryStatus::Foreign),
            TagPreset::SecondaryOutline
        );
        assert_eq!(
            status_tag_preset(EntryStatus::Unknown),
            TagPreset::SecondaryOutline
        );
    }

    #[test]
    fn pill_variants_map_to_presets() {
        assert_eq!(pill_preset(PillVariant::Default), TagPreset::Secondary);
        assert_eq!(pill_preset(PillVariant::Green), TagPreset::Success);
        assert_eq!(pill_preset(PillVariant::Amber), TagPreset::Warning);
        assert_eq!(pill_preset(PillVariant::Red), TagPreset::Danger);
        assert_eq!(pill_preset(PillVariant::Accent), TagPreset::Accent);
        assert_eq!(pill_preset(PillVariant::Gray), TagPreset::SecondaryOutline);
    }

    #[test]
    fn mini_badge_states_map_to_presets() {
        assert_eq!(
            mini_badge_preset(MiniBadgeState::Default),
            TagPreset::SecondaryOutline
        );
        assert_eq!(
            mini_badge_preset(MiniBadgeState::Synced),
            TagPreset::Success
        );
        assert_eq!(mini_badge_preset(MiniBadgeState::Warn), TagPreset::Warning);
    }

    #[test]
    fn image_artifact_prefix_follows_extension() {
        assert!(is_image_artifact("shot.png"));
        assert!(is_image_artifact("trace.PNG"));
        assert!(is_image_artifact("a/b.jpeg"));
        assert!(!is_image_artifact("run.log"));
        assert!(!is_image_artifact("no-ext"));
    }
}
