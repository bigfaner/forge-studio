use crate::common::commit_cache::CommitMetaCache;
use crate::common::labels::time_label;
use crate::{soft_accent, soft_amber, soft_green, soft_red};
use forge_project::CommitSummary;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

// Tag 是块级 flex 盒，放进块级或列向父容器会撑满；行容器 + flex_none 让 chip 在任何父布局下都收缩到内容。
pub(crate) fn tagged(id: SharedString, tag: Tag) -> AnyElement {
    h_flex()
        .id(ElementId::Name(id))
        .test_support()
        .flex_shrink_0()
        .child(tag.flex_none())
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
            Self::Success => {
                let green = soft_green();
                Tag::custom(green.bg, green.text, green.border)
            }
            Self::Warning => {
                let amber = soft_amber();
                Tag::custom(amber.bg, amber.text, amber.border)
            }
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

#[must_use]
pub fn branch_pill(branch: &str) -> AnyElement {
    let branch = SharedString::from(branch.to_owned());
    tagged(
        SharedString::from(format!("tag-{branch}")),
        pill_preset(PillVariant::Gray).tag().child(
            h_flex()
                .gap(px(4.))
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "tag-{branch}-icon"
                        ))))
                        .test_support()
                        .flex_shrink_0()
                        .child(crate::icons::branch_icon()),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "tag-{branch}-text"
                        ))))
                        .test_support()
                        .test_text(branch.clone())
                        .child(branch),
                ),
        ),
    )
}

#[must_use]
pub fn commit_pill(
    id: impl Into<SharedString>,
    cx: &App,
    resolve_project_key: impl Fn(&App) -> SharedString + 'static,
    full_hash: impl Into<SharedString>,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let full_hash = full_hash.into();
    let id = id.into();
    let text_id = SharedString::from(format!("{id}-text"));
    let tooltip_id = ElementId::Name(SharedString::from(format!("{id}-tooltip")));
    let short: String = full_hash.chars().take(8).collect();
    let button = Button::new(id)
        .xsmall()
        .ghost()
        .accessibility_label(full_hash.clone())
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
        .on_click(move |_, window, cx| on_open(window, cx));

    div()
        .id(tooltip_id)
        .tooltip(move |window, cx| {
            let project_key = resolve_project_key(cx);
            let summary =
                CommitMetaCache::get_in(cx, project_key.as_ref(), full_hash.as_ref()).cloned();
            let hash_copy = full_hash.clone();
            Tooltip::element(move |_, cx| commit_tooltip_body(cx, &hash_copy, summary.as_ref()))
                .build(window, cx)
        })
        .child(button)
        .into_any_element()
}

fn commit_tooltip_body(cx: &App, full_hash: &str, summary: Option<&CommitSummary>) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let mut container = v_flex().max_w(px(360.)).gap(px(4.));

    let Some(summary) = summary else {
        return container
            .child(
                div()
                    .id("commit-tip-fallback")
                    .test_support()
                    .test_text(full_hash.to_owned())
                    .font_family(mono)
                    .text_size(px(11.))
                    .text_color(theme.foreground)
                    .child(full_hash.to_owned()),
            )
            .into_any_element();
    };

    let display_hash = if summary.hash.is_empty() {
        full_hash
    } else {
        summary.hash.as_str()
    };
    container = container.child(
        div()
            .id("commit-tip-hash")
            .test_support()
            .test_text(display_hash.to_owned())
            .font_family(mono)
            .text_size(px(11.))
            .text_color(theme.muted_foreground)
            .child(display_hash.to_owned()),
    );

    let time = time_label(&summary.time);
    let mut meta_parts = Vec::new();
    if !summary.author.trim().is_empty() {
        meta_parts.push(summary.author.trim().to_owned());
    }
    if !time.is_empty() {
        meta_parts.push(time);
    }
    if !meta_parts.is_empty() {
        let meta = meta_parts.join(" · ");
        container = container.child(
            div()
                .id("commit-tip-meta")
                .test_support()
                .test_text(meta.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(meta),
        );
    }

    if !summary.subject.trim().is_empty() {
        let subject = summary.subject.trim().to_owned();
        container = container.child(
            div()
                .id("commit-tip-subject")
                .test_support()
                .test_text(subject.clone())
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(subject),
        );
    }

    let body = summary.body.trim();
    if !body.is_empty() {
        container = container.child(
            div()
                .id("commit-tip-body")
                .test_support()
                .test_text(body.to_owned())
                .text_size(px(11.))
                .text_color(theme.secondary_foreground)
                .child(body.to_owned()),
        );
    }

    container.into_any_element()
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
        EntryStatus::Installed => "已安装",
        EntryStatus::Missing => crate::common::labels::ENTRY_MISSING_LABEL,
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

#[must_use]
fn is_video_artifact(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("webm")
                || ext.eq_ignore_ascii_case("mov")
        })
}

fn artifact_chip_prefix(name: &str) -> &'static str {
    if is_video_artifact(name) {
        "▶ "
    } else if is_image_artifact(name) {
        "▣ "
    } else {
        "⌁ "
    }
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
/// （▶ 视频 / ▣ 图片 / ⌁ 其余）。可点时由调用方用 `Button::ghost().child(chip)` 包裹。
#[must_use]
pub fn chip_file(cx: &App, name: impl Into<SharedString>) -> Tag {
    let name = name.into();
    let prefix = artifact_chip_prefix(&name);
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
        assert_eq!(status_word(EntryStatus::Installed), "已安装");
        assert_eq!(status_word(EntryStatus::Missing), "未安装");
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

    #[test]
    fn video_artifact_prefix_follows_extension() {
        assert!(is_video_artifact("walkthrough.mp4"));
        assert!(is_video_artifact("clip.WEBM"));
        assert!(is_video_artifact("a/b/demo.Mov"));
        assert!(!is_video_artifact("shot.png"));
        assert!(!is_video_artifact("run.log"));
        assert!(!is_video_artifact("no-ext"));
        assert_eq!(artifact_chip_prefix("walkthrough.mp4"), "▶ ");
        assert_eq!(artifact_chip_prefix("shot.png"), "▣ ");
        assert_eq!(artifact_chip_prefix("run.log"), "⌁ ");
    }

    #[test]
    fn image_format_maps_all_supported_extensions() {
        use std::path::Path;

        let cases = [
            ("a.png", Some(gpui_kit::ImageFormat::Png)),
            ("a.JPG", Some(gpui_kit::ImageFormat::Jpeg)),
            ("a.jpeg", Some(gpui_kit::ImageFormat::Jpeg)),
            ("a.gif", Some(gpui_kit::ImageFormat::Gif)),
            ("a.svg", Some(gpui_kit::ImageFormat::Svg)),
            ("a.webp", Some(gpui_kit::ImageFormat::Webp)),
            ("a.BMP", Some(gpui_kit::ImageFormat::Bmp)),
            ("a.mp4", None),
            ("a.log", None),
            ("a.md", None),
            ("dir.v1/noext", None),
        ];
        for (path, expected) in cases {
            assert_eq!(image_format(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn artifact_chip_prefix_covers_video_image_log_and_report() {
        for video in ["demo.mp4", "clip.webm", "walk.MOV", "nested/rec.Mp4"] {
            assert!(is_video_artifact(video), "{video}");
            assert!(!is_image_artifact(video), "{video}");
            assert_eq!(artifact_chip_prefix(video), "▶ ", "{video}");
        }
        for image in [
            "shot.png",
            "shot.jpg",
            "shot.jpeg",
            "anim.gif",
            "icon.svg",
            "frame.webp",
            "raw.bmp",
        ] {
            assert!(is_image_artifact(image), "{image}");
            assert!(!is_video_artifact(image), "{image}");
            assert_eq!(artifact_chip_prefix(image), "▣ ", "{image}");
        }
        for other in [
            "trace.log",
            "report.md",
            "summary.json",
            "out.txt",
            "dir.v1/plain",
        ] {
            assert!(!is_video_artifact(other), "{other}");
            assert!(!is_image_artifact(other), "{other}");
            assert_eq!(artifact_chip_prefix(other), "⌁ ", "{other}");
        }
    }

    #[gpui_kit::test]
    fn commit_tooltip_body_renders_summary_and_fallback(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, Render, VisualTestContext};

        struct Host(CommitSummary);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                v_flex()
                    .child(commit_tooltip_body(cx, &self.0.hash, Some(&self.0)))
                    .child(commit_tooltip_body(cx, "cafebabe1234567890abcdef", None))
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let summary = CommitSummary {
            hash: "deadbeef1234567890abcdef1234567890abcdef".to_owned(),
            author: "Alice".to_owned(),
            time: "2026-12-26T10:00:00Z".to_owned(),
            subject: "feat: add tooltip".to_owned(),
            body: "line 1\nline 2".to_owned(),
        };
        let window = cx.add_window(|_, _| Host(summary));
        let mut vcx = VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let text_of = |id: &'static str| {
                gpui_kit::base::test_support::texts(window)
                    .into_iter()
                    .find(|t| t.path().last() == Some(&ElementId::from(id)))
                    .map_or_default(|t| t.text().to_owned())
            };
            assert_eq!(
                text_of("commit-tip-hash"),
                "deadbeef1234567890abcdef1234567890abcdef"
            );
            assert!(text_of("commit-tip-meta").contains("Alice"));
            assert_eq!(text_of("commit-tip-subject"), "feat: add tooltip");
            assert_eq!(text_of("commit-tip-body"), "line 1\nline 2");
            assert_eq!(text_of("commit-tip-fallback"), "cafebabe1234567890abcdef");
        });
    }
}
