use std::hash::{DefaultHasher, Hasher};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use mermaid_rs_renderer::Theme as LibTheme;

#[derive(Clone, Debug)]
pub struct DiagramTheme {
    primary: Hsla,
    primary_foreground: Hsla,
    secondary: Hsla,
    secondary_foreground: Hsla,
    muted: Hsla,
    accent: Hsla,
    accent_foreground: Hsla,
    border: Hsla,
    foreground: Hsla,
    muted_foreground: Hsla,
    background: Hsla,
    popover: Hsla,
    font_size: f32,
}

impl DiagramTheme {
    pub fn from_app(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            primary: theme.primary,
            primary_foreground: theme.primary_foreground,
            secondary: theme.secondary,
            secondary_foreground: theme.secondary_foreground,
            muted: theme.muted,
            accent: theme.accent,
            accent_foreground: theme.accent_foreground,
            border: theme.border,
            foreground: theme.foreground,
            muted_foreground: theme.muted_foreground,
            background: theme.background,
            popover: theme.popover,
            font_size: f32::from(theme.font_size),
        }
    }

    #[must_use]
    pub(crate) fn font_size(&self) -> f32 {
        self.font_size
    }

    #[must_use]
    pub fn token_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for color in [
            self.primary,
            self.primary_foreground,
            self.secondary,
            self.secondary_foreground,
            self.muted,
            self.accent,
            self.accent_foreground,
            self.border,
            self.foreground,
            self.muted_foreground,
            self.background,
            self.popover,
        ] {
            mix_color(&mut hasher, color);
        }
        hasher.write(&self.font_size.to_bits().to_le_bytes());
        hasher.finish()
    }

    #[must_use]
    pub fn to_lib_theme(&self) -> LibTheme {
        let mut theme = LibTheme::mermaid_default();
        let bg = self.background;
        let tint = |color: Hsla, factor: f32| hex(bg.blend(color.opacity(factor)), bg);
        theme.primary_color = hex(self.popover, bg);
        theme.primary_text_color = tint(self.primary, 0.85);
        theme.primary_border_color = tint(self.primary, 0.55);
        theme.line_color = tint(self.muted_foreground, 0.55);
        theme.secondary_color = hex(self.secondary, bg);
        theme.tertiary_color = hex(self.muted, bg);
        theme.edge_label_background = hex(bg, bg);
        theme.cluster_background = hex(self.muted, bg);
        theme.cluster_border = hex(self.border, bg);
        theme.background = hex(bg, bg);
        theme.text_color = hex(self.foreground, bg);
        theme.sequence_actor_fill = hex(self.secondary, bg);
        theme.sequence_actor_border = hex(self.border, bg);
        theme.sequence_actor_line = hex(self.border, bg);
        theme.sequence_note_fill = hex(self.popover, bg);
        theme.sequence_note_border = hex(self.border, bg);
        theme.sequence_activation_fill = hex(self.accent, bg);
        theme.sequence_activation_border = hex(self.accent_foreground, bg);
        theme.font_size = self.font_size;
        theme
    }
}

#[cfg(test)]
pub(crate) fn test_theme() -> DiagramTheme {
    let color = |value: u32| gpui_kit::rgb(value).into();
    DiagramTheme {
        primary: color(0x25_63eb),
        primary_foreground: color(0xff_ffff),
        secondary: color(0xf1_f3f6),
        secondary_foreground: color(0x4b_5563),
        muted: color(0xf1_f3f6),
        accent: color(0xee_f1f5),
        accent_foreground: color(0x11_1827),
        border: color(0xe5_e7eb),
        foreground: color(0x11_1827),
        muted_foreground: color(0x6b_7280),
        background: color(0xf7_f8fa),
        popover: color(0xff_ffff),
        font_size: 13.,
    }
}

fn mix_color(hasher: &mut DefaultHasher, color: Hsla) {
    let rgba = color.to_rgb();
    for channel in [rgba.r, rgba.g, rgba.b, rgba.a] {
        hasher.write(&channel.to_bits().to_le_bytes());
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "把 0..1 浮点通道量化为 0..255 字节是十六进制色值的定义"
)]
fn hex(color: Hsla, background: Hsla) -> String {
    let rgba = background.blend(color).to_rgb();
    let byte = |channel: f32| ((channel.clamp(0., 1.)) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(rgba.r),
        byte(rgba.g),
        byte(rgba.b)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    fn studio_app(cx: &mut gpui_kit::TestAppContext) -> (DiagramTheme, Hsla) {
        cx.update(|cx: &mut App| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
            let theme = cx.theme();
            (DiagramTheme::from_app(cx), theme.foreground)
        })
    }

    #[gpui_kit::test]
    fn maps_colors_from_app_theme(cx: &mut gpui_kit::TestAppContext) {
        let (diagram, foreground) = studio_app(cx);
        let lib = diagram.to_lib_theme();
        assert_eq!(lib.primary_color, hex(diagram.popover, diagram.background));
        assert_eq!(lib.text_color, hex(foreground, diagram.background));
    }

    #[gpui_kit::test]
    fn opaque_foreground_is_not_swallowed_by_background(cx: &mut gpui_kit::TestAppContext) {
        let (diagram, foreground) = studio_app(cx);
        let text = hex(foreground, diagram.background);
        let bg = hex(diagram.background, diagram.background);
        assert_ne!(text, bg, "不透明前景色被背景吞没：文字与背景同色");
    }

    #[gpui_kit::test]
    fn token_hash_tracks_theme_changes(cx: &mut gpui_kit::TestAppContext) {
        let (diagram, _) = studio_app(cx);
        let mut darker = diagram.clone();
        darker.foreground = rgb(0x00_0000).into();
        assert_ne!(diagram.token_hash(), darker.token_hash());
    }

    #[gpui_kit::test]
    fn does_not_set_font_family(cx: &mut gpui_kit::TestAppContext) {
        let (diagram, _) = studio_app(cx);
        assert_eq!(
            diagram.to_lib_theme().font_family,
            mermaid_rs_renderer::Theme::mermaid_default().font_family
        );
    }
}
