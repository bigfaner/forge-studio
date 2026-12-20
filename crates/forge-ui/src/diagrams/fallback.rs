use crate::common::widgets::{PillVariant, mono_text_block, pill};
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fallback {
    Unsupported(&'static str),
    Parse(String),
    Render(String),
    TooLong,
}

impl Fallback {
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unsupported(_) | Self::TooLong => "不支持",
            Self::Parse(_) | Self::Render(_) => "渲染失败",
        }
    }

    #[must_use]
    pub fn reason(&self) -> String {
        match self {
            Self::Unsupported(reason) => (*reason).to_owned(),
            Self::Parse(message) => format!("解析失败：{message}"),
            Self::Render(message) => message.clone(),
            Self::TooLong => "源超过 32 KiB 上限".to_owned(),
        }
    }

    #[must_use]
    pub fn variant(&self) -> PillVariant {
        match self {
            Self::Unsupported(_) | Self::TooLong => PillVariant::Default,
            Self::Parse(_) | Self::Render(_) => PillVariant::Red,
        }
    }
}

#[must_use]
pub fn fallback_element(cx: &App, source: &str, reason: &Fallback) -> AnyElement {
    v_flex()
        .gap_1()
        .child(mono_text_block(cx, source))
        .child(pill(
            cx,
            reason.variant(),
            format!("{}：{}", reason.label(), reason.reason()),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_split_supported_vs_render_failure() {
        assert_eq!(Fallback::Unsupported("x").label(), "不支持");
        assert_eq!(Fallback::TooLong.label(), "不支持");
        assert_eq!(Fallback::Parse("e".into()).label(), "渲染失败");
        assert_eq!(Fallback::Render("e".into()).label(), "渲染失败");
    }

    #[test]
    fn reason_text_per_variant() {
        assert_eq!(
            Fallback::Unsupported("无法识别图类型").reason(),
            "无法识别图类型"
        );
        assert_eq!(
            Fallback::Parse("bad line".into()).reason(),
            "解析失败：bad line"
        );
        assert_eq!(Fallback::Render("boom".into()).reason(), "boom");
        assert_eq!(Fallback::TooLong.reason(), "源超过 32 KiB 上限");
    }

    #[test]
    fn variants_split_default_vs_red() {
        assert_eq!(Fallback::TooLong.variant(), PillVariant::Default);
        assert_eq!(Fallback::Render("e".into()).variant(), PillVariant::Red);
    }
}
