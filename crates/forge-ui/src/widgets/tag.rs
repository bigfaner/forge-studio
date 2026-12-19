use crate::{border_strong, soft_accent, soft_amber, soft_green, soft_red};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, px};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniBadgeState {
    Default,
    Synced,
    Warn,
}

#[must_use]
pub fn mini_badge(
    cx: &App,
    state: MiniBadgeState,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, border, fg) = match state {
        MiniBadgeState::Default => (theme.muted, theme.border, theme.muted_foreground),
        MiniBadgeState::Synced => {
            let green = soft_green();
            (green.bg, green.border, green.text)
        }
        MiniBadgeState::Warn => {
            let amber = soft_amber();
            (amber.bg, amber.border, amber.text)
        }
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(10.5))
        .text_color(fg)
        .whitespace_nowrap()
        .child(text.into())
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
pub fn pill(cx: &App, variant: PillVariant, text: impl Into<SharedString>) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, border, fg) = match variant {
        PillVariant::Default => (theme.secondary, border_strong(), theme.secondary_foreground),
        PillVariant::Green => {
            let green = soft_green();
            (green.bg, green.border, green.text)
        }
        PillVariant::Amber => {
            let amber = soft_amber();
            (amber.bg, amber.border, amber.text)
        }
        PillVariant::Red => {
            let red = soft_red();
            (red.bg, red.border, red.text)
        }
        PillVariant::Accent => {
            let accent = soft_accent();
            (accent.bg, accent.border, accent.text)
        }
        PillVariant::Gray => (theme.muted, border_strong(), theme.muted_foreground),
    };
    h_flex()
        .flex_shrink_0()
        .h(px(20.))
        .items_center()
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(11.5))
        .text_color(fg)
        .whitespace_nowrap()
        .child(text.into())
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
pub fn status_word(status: forge_agents::EntryStatus) -> &'static str {
    match status {
        forge_agents::EntryStatus::Installed => "已装",
        forge_agents::EntryStatus::Missing => "未装",
        forge_agents::EntryStatus::Stale => "待更新",
        forge_agents::EntryStatus::PendingUninstall => "待卸载",
        forge_agents::EntryStatus::Foreign => "外部",
        forge_agents::EntryStatus::Unknown => "未知",
    }
}

#[must_use]
pub fn status_pill_variant(status: forge_agents::EntryStatus) -> PillVariant {
    match status {
        forge_agents::EntryStatus::Installed => PillVariant::Green,
        forge_agents::EntryStatus::Missing | forge_agents::EntryStatus::Foreign => {
            PillVariant::Default
        }
        forge_agents::EntryStatus::Stale | forge_agents::EntryStatus::PendingUninstall => {
            PillVariant::Amber
        }
        forge_agents::EntryStatus::Unknown => PillVariant::Gray,
    }
}

#[must_use]
fn status_mini_state(status: forge_agents::EntryStatus) -> MiniBadgeState {
    match status {
        forge_agents::EntryStatus::Installed => MiniBadgeState::Synced,
        forge_agents::EntryStatus::Stale | forge_agents::EntryStatus::PendingUninstall => {
            MiniBadgeState::Warn
        }
        _ => MiniBadgeState::Default,
    }
}

#[must_use]
pub fn status_badges(
    cx: &App,
    agents: &[&'static str],
    statuses: &[forge_agents::EntryStatus],
) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            let word = status_word(*status);
            let text: SharedString = match *status {
                forge_agents::EntryStatus::Installed | forge_agents::EntryStatus::Missing => {
                    (*agent).into()
                }
                _ => format!("{agent} {word}").into(),
            };
            mini_badge(cx, status_mini_state(*status), text)
        }))
        .into_any_element()
}

#[must_use]
pub fn status_pills(
    cx: &App,
    agents: &[&'static str],
    statuses: &[forge_agents::EntryStatus],
) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            let word = status_word(*status);
            let text: SharedString = match *status {
                forge_agents::EntryStatus::Installed | forge_agents::EntryStatus::Missing => {
                    (*agent).into()
                }
                _ => format!("{agent} {word}").into(),
            };
            pill(cx, status_pill_variant(*status), text)
        }))
        .into_any_element()
}
