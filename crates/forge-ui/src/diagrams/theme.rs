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

    fn appearance(&self) -> Appearance {
        if self.background.l < 0.5 {
            Appearance::Dark
        } else {
            Appearance::Light
        }
    }

    fn theme_document(&self) -> Option<ThemeDocument> {
        let bg = self.background;
        let background = hex(bg, bg);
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
                "callout": surface_callout,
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

        serde_json::from_value::<ThemeDocument>(document).ok()
    }

    #[must_use]
    pub fn to_lib_theme(&self) -> MermanTheme {
        let bg = self.background;
        let appearance = self.appearance();
        let background = hex(bg, bg);
        let background_color = merman_color(bg, bg);
        let text_color = hex(self.foreground, bg);

        let selection = self
            .theme_document()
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
        muted: color(0xec_eff3),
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

#[cfg(test)]
pub(crate) fn dark_test_theme() -> DiagramTheme {
    let color = |value: u32| gpui_kit::rgb(value).into();
    DiagramTheme {
        primary: color(0x60_a5fa),
        primary_foreground: color(0x0b_1120),
        secondary: color(0x24_3042),
        secondary_foreground: color(0xcb_d5e1),
        muted: color(0x1e_293b),
        accent: color(0x33_4155),
        accent_foreground: color(0xf8_fafc),
        border: color(0x47_5569),
        foreground: color(0xf9_fafb),
        muted_foreground: color(0x94_a3b8),
        background: color(0x11_1827),
        popover: color(0x1f_2937),
        font_size: 14.,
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
        let dark = dark_test_theme();
        let mapped = dark.to_lib_theme();
        assert_eq!(mapped.background, "#111827");
        assert_eq!(mapped.text_color, "#f9fafb");
        assert_eq!(mapped.background_color, Color::rgb(0x11, 0x18, 0x27));
    }

    fn assert_all_tokens_mapped(diagram: &DiagramTheme, expected_appearance: Appearance) {
        let document = diagram.theme_document().expect("theme document parses");
        let resolved = merman::theme::ThemeCompiler::new()
            .compile(&document, Some(diagram.appearance()))
            .expect("theme document compiles");
        assert_eq!(resolved.appearance(), expected_appearance);

        let bg = diagram.background;
        let roles = resolved.roles();
        assert_eq!(
            roles.canvas,
            merman::theme::Paint::Solid(merman_color(bg, bg))
        );
        assert_eq!(roles.surface_node, merman_color(diagram.popover, bg));
        assert_eq!(roles.surface_container, merman_color(diagram.muted, bg));
        assert_eq!(roles.surface_callout, merman_color(diagram.secondary, bg));
        assert_eq!(roles.surface_emphasis, merman_color(diagram.accent, bg));
        assert_eq!(roles.stroke_border, merman_color(diagram.border, bg));
        assert_eq!(
            roles.stroke_connector,
            merman_color(bg.blend(diagram.muted_foreground.opacity(0.65)), bg)
        );
        assert_eq!(
            roles.stroke_guide,
            merman_color(bg.blend(diagram.border.opacity(0.85)), bg)
        );
        assert_eq!(roles.text_primary, merman_color(diagram.foreground, bg));
        assert_eq!(roles.text_title, merman_color(diagram.foreground, bg));
        assert_eq!(roles.text_muted, merman_color(diagram.muted_foreground, bg));
        assert_eq!(
            roles.text_callout,
            merman_color(diagram.secondary_foreground, bg)
        );
        assert_eq!(
            roles.text_on_emphasis,
            merman_color(diagram.accent_foreground, bg)
        );
        assert_eq!(roles.status_info, merman_color(diagram.primary, bg));

        let form_json = serde_json::to_value(resolved.form()).expect("serialize form");
        assert_eq!(form_json["edge_label_bg"], "canvas");
        assert!(
            (resolved.typography().base_size_px - f64::from(diagram.font_size.clamp(10., 24.)))
                .abs()
                < f64::EPSILON
        );
    }

    #[gpui_kit::test]
    fn maps_all_light_theme_tokens_without_fallback(cx: &mut gpui_kit::TestAppContext) {
        let (studio_light, _) = studio_app(cx);
        assert_all_tokens_mapped(&studio_light, Appearance::Light);
        assert_all_tokens_mapped(&test_theme(), Appearance::Light);
    }

    #[test]
    fn maps_all_dark_theme_tokens_without_fallback() {
        assert_all_tokens_mapped(&dark_test_theme(), Appearance::Dark);
    }
}
