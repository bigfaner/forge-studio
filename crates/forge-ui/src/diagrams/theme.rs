use std::hash::{DefaultHasher, Hasher};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use merman::theme::{Appearance, BuiltinPreset, Color, ThemeDocument, ThemeSelection};

#[derive(Clone, Debug)]
pub struct MermanTheme {
    pub background: String,
    pub background_color: Color,
    pub text_color: String,
    pub selection: ThemeSelection,
}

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
    pub fn to_lib_theme(&self) -> MermanTheme {
        let bg = self.background;
        let appearance = if bg.l < 0.5 {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        let background = hex(bg, bg);
        let background_color = merman_color(bg, bg);
        let text_color = hex(self.foreground, bg);
        let primary = hex(self.primary, bg);
        let surface_node = hex(self.popover, bg);
        let surface_container = hex(self.muted, bg);
        let surface_callout = hex(self.secondary, bg);
        let surface_emphasis = hex(self.accent, bg);
        let border = hex(self.border, bg);
        let connector = hex(bg.blend(self.muted_foreground.opacity(0.65)), bg);
        let guide = hex(bg.blend(self.border.opacity(0.85)), bg);
        let muted_text = hex(self.muted_foreground, bg);
        let accent_text = hex(self.accent_foreground, bg);
        let secondary_text = hex(self.secondary_foreground, bg);

        let document = serde_json::json!({
            "schema_version": 2,
            "extends": BuiltinPreset::Studio.as_str(),
            "seed": {
                "canvas": background,
                "ink": text_color,
                "accent": primary,
                "surface": surface_node,
            },
            "roles": {
                "canvas": background,
                "surface.node": surface_node,
                "surface.container": surface_container,
                "surface.callout": surface_callout,
                "surface.emphasis": surface_emphasis,
                "stroke.border": border,
                "stroke.connector": connector,
                "stroke.guide": guide,
                "text.primary": text_color,
                "text.muted": muted_text,
                "text.title": text_color,
                "text.callout": secondary_text,
                "text.on_emphasis": accent_text,
                "status.info": primary,
            },
            "form": {
                "edge_label_bg": "canvas",
            },
            "typography": {
                "base_size_px": f64::from(self.font_size.clamp(10., 24.)),
            },
        });

        let selection = serde_json::from_value::<ThemeDocument>(document)
            .ok()
            .and_then(|doc| ThemeSelection::document(doc, Some(appearance)).ok())
            .unwrap_or_else(|| ThemeSelection::preset(BuiltinPreset::Studio, Some(appearance)))
            .with_background(background_color);

        MermanTheme {
            background,
            background_color,
            text_color,
            selection,
        }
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
    reason = "把 0..1 浮点通道量化为 0..255 字节是 RGB 通道编码的定义"
)]
fn rgb_bytes(color: Hsla, background: Hsla) -> (u8, u8, u8) {
    let rgba = background.blend(color).to_rgb();
    let byte = |channel: f32| ((channel.clamp(0., 1.)) * 255.).round() as u8;
    (byte(rgba.r), byte(rgba.g), byte(rgba.b))
}

fn hex(color: Hsla, background: Hsla) -> String {
    let (r, g, b) = rgb_bytes(color, background);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn merman_color(color: Hsla, background: Hsla) -> Color {
    let (r, g, b) = rgb_bytes(color, background);
    Color::rgb(r, g, b)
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
        assert_eq!(lib.background, hex(diagram.background, diagram.background));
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

    #[test]
    fn maps_dark_background_without_falling_back() {
        let mut dark = test_theme();
        dark.background = rgb(0x11_1827).into();
        dark.foreground = rgb(0xf9_fafb).into();
        dark.popover = rgb(0x1f_2937).into();
        dark.muted = rgb(0x1f_2937).into();
        let mapped = dark.to_lib_theme();
        assert_eq!(mapped.background, "#111827");
        assert_eq!(mapped.text_color, "#f9fafb");
    }
}
