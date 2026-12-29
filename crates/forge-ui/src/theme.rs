//! Studio 主题正本：全部取色的唯一来源。
//!
//! 主题字段映射见 `.forge/specs/studio-shell-common/design/ui-usage.md` §0.B；
//! 例外色（类型调色板、四态高亮、状态三色）只从这里引用，页面模块不写裸 hex
//! （`theme_hex_guard` 测试强制）。

use gpui_kit::{Anchor, App, Hsla, px, rgb};

const STUDIO_THEME: &str = r##"{
  "themes": [
    {
      "is_default": false,
      "name": "Studio Light",
      "mode": "light",
      "font.size": 13.5,
      "font.family": "Microsoft YaHei UI",
      "mono_font.family": "Consolas",
      "mono_font.size": 12,
      "radius": 7,
      "radius.lg": 10,
      "colors": {
        "background": "#f6f7f9",
        "foreground": "#111827",
        "border": "#e6e8ec",
        "input.border": "#d4d8df",
        "secondary.background": "#ffffff",
        "secondary.hover.background": "#eef0f4",
        "secondary.active.background": "#eaedf2",
        "secondary.foreground": "#4b5563",
        "accent.background": "#eef0f4",
        "accent.foreground": "#111827",
        "primary.background": "#111827",
        "primary.hover.background": "#272f3f",
        "primary.foreground": "#ffffff",
        "button.background": "#ffffff",
        "button.hover.background": "#eef0f4",
        "button.active.background": "#eaedf2",
        "button.foreground": "#4b5563",
        "button.primary.background": "#111827",
        "button.primary.hover.background": "#272f3f",
        "button.primary.active.background": "#272f3f",
        "button.primary.foreground": "#ffffff",
        "muted.background": "#f3f4f6",
        "muted.foreground": "#6b7280",
        "popover.background": "#ffffff",
        "popover.foreground": "#111827",
        "title_bar.background": "#ffffff",
        "title_bar.border": "#e6e8ec",
        "sidebar.background": "#ffffff",
        "sidebar.foreground": "#4b5563",
        "sidebar.border": "#e6e8ec",
        "sidebar.accent.background": "#eaedf2",
        "sidebar.accent.foreground": "#111827",
        "ring": "#111827",
        "selection.background": "#eaedf2",
        "list.active.background": "#eaedf2",
        "list.hover.background": "#eef0f4",
        "tab_bar.background": "#ffffff",
        "tab_bar.segmented.background": "#e5e7eb",
        "switch.background": "#d4d8df",
        "tab.foreground": "#6b7280",
        "tab.active.background": "#ffffff",
        "tab.active.foreground": "#111827",
        "description_list.label.background": "#f3f4f6",
        "description_list.label.foreground": "#6b7280",
        "success.background": "#22c55e",
        "success.foreground": "#052e16",
        "success.hover.background": "#bbf7d0",
        "button.success.background": "#16a34a",
        "button.success.hover.background": "#15803d",
        "button.success.foreground": "#ffffff",
        "warning.background": "#fffbeb",
        "warning.foreground": "#b45309",
        "warning.hover.background": "#fde68a",
        "button.warning.background": "#d97706",
        "button.warning.hover.background": "#b45309",
        "button.warning.foreground": "#ffffff",
        "danger.background": "#ef4444",
        "danger.foreground": "#2a0606",
        "danger.hover.background": "#fecaca",
        "button.danger.background": "#dc2626",
        "button.danger.hover.background": "#b91c1c",
        "button.danger.foreground": "#ffffff",
        "scrollbar.background": "#f6f7f900",
        "scrollbar.thumb.background": "#9ca3afcc",
        "scrollbar.thumb.hover.background": "#6b7280"
      }
    }
  ]
}"##;

const STUDIO_THEME_NAME: &str = "Studio Light";

pub const FONT_SIZE_TITLE: f32 = 16.0;
pub const FONT_SIZE_BODY: f32 = 13.5;
pub const FONT_SIZE_META: f32 = 12.5;
pub const FONT_SIZE_BADGE: f32 = 11.0;

#[must_use]
pub const fn platform_font_families() -> (&'static str, &'static str) {
    #[cfg(target_os = "windows")]
    {
        ("Microsoft YaHei UI", "Consolas")
    }
    #[cfg(not(target_os = "windows"))]
    {
        ("PingFang SC", "Menlo")
    }
}

#[expect(
    clippy::expect_used,
    reason = "启动期主题解析失败即无法渲染，直接中止进程"
)]
pub fn apply_studio_theme(cx: &mut App) {
    use gpui_kit::component::theme::{Theme, ThemeRegistry};

    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(STUDIO_THEME)
        .expect("解析 studio 主题 JSON");
    let config = std::rc::Rc::clone(&ThemeRegistry::global(cx).themes()[STUDIO_THEME_NAME]);
    let (sans, mono) = platform_font_families();
    Theme::update(cx, |theme| {
        theme.apply_config(&config);
        theme.font_family = sans.into();
        theme.mono_font_family = mono.into();
        // 用户裁决 2026-12-25：toast 落右下角不盖详情头动作区；堆叠间距由 gpui-kit ToastStack 实测驱动。
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.margins.bottom = px(36.);
    });
}

/// 类型调色板：按类型排序序号取色（ui-usage §0.B）。
pub const TYPE_PALETTE: [u32; 12] = [
    0x25_63_eb, 0x7c_3a_ed, 0x08_91_b2, 0x05_96_69, 0xd9_77_06, 0xdc_26_26, 0xdb_27_77, 0x4f_46_e5,
    0x0d_94_88, 0x93_33_ea, 0xca_8a_04, 0x65_a3_0d,
];

#[must_use]
pub fn type_color(index: usize) -> Hsla {
    rgb(TYPE_PALETTE[index % TYPE_PALETTE.len()]).into()
}

/// 四态高亮色对：`(边框, 底色)`，连线画布与节点卡共用（ui-usage §5）。
pub mod hl {
    pub const HL: (u32, u32) = (0x93_c5_fd, 0xf8_fb_ff);
    pub const HL_PASS: (u32, u32) = (0x86_ef_ac, 0xf6_fe_f9);
    pub const HL_WAIT: (u32, u32) = (0xfc_d3_4d, 0xff_fd_f5);
    pub const HL_BLOCK: (u32, u32) = (0xfc_a5_a5, 0xff_f8_f8);
}

/// 连线画布边色（ui-usage §5）：默认 / 压暗 / 下游与兄弟 / 上游三态。
pub mod wire {
    pub const IDLE: u32 = 0xcb_d5_e1;
    pub const DIM: u32 = 0xe5_e7_eb;
    pub const DOWN: u32 = 0x93_c5_fd;
    pub const UP_PASS: u32 = 0x4a_de_80;
    pub const UP_BLOCK: u32 = 0xf8_71_71;
    pub const UP_WAIT: u32 = 0xfb_bf_24;
    pub const DAG_IDLE: u32 = 0x94_a3_b8; // ui-usage §3.3：前置非 completed / blocked 的其它灰
}

/// 压暗透明度：dim 节点 .22、AC 行 .3（ui-usage §5）。
pub const DIM_NODE_OPACITY: f32 = 0.22;
pub const DIM_ROW_OPACITY: f32 = 0.3;

/// 状态三色（状态点）：有待裁决琥珀 / 运行与完成绿 / 失败与 Bug 红。
pub const DOT_AMBER: u32 = 0xd9_77_06;
pub const DOT_GREEN: u32 = 0x16_a3_4a;
pub const DOT_RED: u32 = 0xdc_26_26;
pub const DOT_NEUTRAL: u32 = 0x9c_a3_af; // 中性点灰 --tx-4
pub const TX_PLACEHOLDER: u32 = 0x9c_a3_af; // 占位 / 元信息文字 --tx-4

#[must_use]
pub fn dot_color(dot: u32) -> Hsla {
    rgb(dot).into()
}

#[derive(Clone, Copy, Debug)]
pub struct SoftPalette {
    pub bg: Hsla,
    pub border: Hsla,
    pub text: Hsla,
}

fn soft(bg: u32, border: u32, text: u32) -> SoftPalette {
    SoftPalette {
        bg: rgb(bg).into(),
        border: rgb(border).into(),
        text: rgb(text).into(),
    }
}

#[must_use]
pub fn soft_green() -> SoftPalette {
    soft(0xF0_FD_F4, 0xBB_F7_D0, 0x15_80_3D)
}

#[must_use]
pub fn soft_amber() -> SoftPalette {
    soft(0xFF_FB_EB, 0xFD_E6_8A, 0xB4_53_09)
}

#[must_use]
pub fn soft_red() -> SoftPalette {
    soft(0xFE_F2_F2, 0xFE_CA_CA, 0xB9_1C_1C)
}

#[must_use]
pub fn soft_accent() -> SoftPalette {
    soft(0xEF_F6_FF, 0xBD_DB_FE, 0x1D_4E_D8)
}

/// 卡头与分页条浅底（原型 `#fafbfc`：CardHead / ListCap 分页条 / 过滤栏共用）。
pub const HEAD_SURFACE: u32 = 0xfa_fb_fc;

/// KPI 格悬停底（原型 `.kpi:hover` `#fcfcfd`）。
pub const KPI_HOVER_SURFACE: u32 = 0xfc_fc_fd;

#[must_use]
pub fn head_surface() -> Hsla {
    rgb(HEAD_SURFACE).into()
}

#[must_use]
pub fn kpi_hover_surface() -> Hsla {
    rgb(KPI_HOVER_SURFACE).into()
}

#[must_use]
pub fn border_strong() -> Hsla {
    rgb(0xD4_D8_DF).into()
}

/// 墨底白字 12px 悬浮提示的覆写（Styled refinement 盖过 Tooltip 默认 popover 配色）。
pub fn ink_tooltip()
-> impl Fn(gpui_kit::component::tooltip::Tooltip) -> gpui_kit::component::tooltip::Tooltip {
    |tooltip| {
        use gpui_kit::Styled as _;
        tooltip
            .bg(rgb(0x11_18_27))
            .text_color(rgb(0xff_ff_ff))
            .text_size(px(12.))
    }
}

#[cfg(test)]
mod theme_hex_guard {
    use std::path::Path;

    fn contrast_ratio(a: gpui_kit::Hsla, b: gpui_kit::Hsla) -> f32 {
        let lum = |c: gpui_kit::Hsla| {
            let r = c.to_rgb();
            let chan = |v: f32| {
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * chan(r.r) + 0.7152 * chan(r.g) + 0.0722 * chan(r.b)
        };
        let (l1, l2) = (lum(a), lum(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    fn page_sources() -> Vec<std::path::PathBuf> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&src).expect("读 src 目录") {
            let path = entry.expect("src 条目").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.ends_with("_page.rs") || name == "shell.rs" {
                files.push(path);
            }
        }
        let pages = src.join("pages");
        if pages.is_dir() {
            for entry in walk(&pages) {
                files.push(entry);
            }
        }
        let common = src.join("common");
        if common.is_dir() {
            for entry in walk(&common) {
                files.push(entry);
            }
        }
        files
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).expect("读 pages 目录") {
            let path = entry.expect("pages 条目").path();
            if path.is_dir() {
                files.extend(walk(&path));
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
        files
    }

    fn bare_hex_hits(source: &str) -> Vec<&str> {
        let is_hex = |b: u8| b.is_ascii_hexdigit();
        let mut hits = Vec::new();
        let bytes = source.as_bytes();
        for (ix, _) in source.char_indices() {
            let (prefix_len, hex_len) = if bytes[ix..].starts_with(b"0x") {
                (2usize, 6usize)
            } else if bytes[ix] == b'#' {
                (1usize, 6usize)
            } else {
                continue;
            };
            let hex = ix + prefix_len..ix + prefix_len + hex_len;
            if hex.end <= bytes.len() && bytes[hex.clone()].iter().all(|&b| is_hex(b)) {
                hits.push(&source[ix..hex.end]);
            }
        }
        hits
    }

    #[gpui_kit::test]
    fn toast_placed_bottom_right(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::Anchor as PlacementAnchor;

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::apply_studio_theme(cx);
            gpui_kit::component::theme::Theme::update(cx, |theme| {
                assert_eq!(
                    theme.notification.placement,
                    PlacementAnchor::BottomRight,
                    "toast 应落右下角，不得盖页面动作区（用户裁决 2026-12-25）"
                );
                assert_eq!(
                    theme.notification.margins.bottom,
                    gpui_kit::px(36.),
                    "toast 底边距应设为 36px 以避让 24px 状态栏"
                );
                assert!(
                    theme.notification.margins.bottom.as_f32() > crate::shell::STATUS_BAR_HEIGHT,
                    "toast 底边距应大于状态栏高度"
                );
            });
        });
    }

    struct ToastProbe;

    impl gpui_kit::Render for ToastProbe {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::{InteractiveElement as _, Styled as _};
            gpui_kit::div().id("toast-probe").size_full()
        }
    }

    /// toast 静止时完整落在视口内且不盖状态栏（把走查场景的视口断言集成化：
    /// 入场动画走完后采样，钳制语义由 theme margins 承担）。
    #[gpui_kit::test]
    fn toast_rests_inside_viewport_above_status_bar(cx: &mut gpui_kit::TestAppContext) {
        use std::time::Duration;

        use gpui_kit::AppContext as _;
        use gpui_kit::component::Root;
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::component::notification::Notification;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::apply_studio_theme(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|_| ToastProbe);
            Root::new(view, window, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.push_notification(Notification::success("视口钳制走查"), cx);
        })
        .expect("推 toast");
        cx.executor().advance_clock(Duration::from_millis(700));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let bounds = window
                .find(gpui_kit::ElementId::from("notification"))
                .bounds();
            let viewport = window.viewport_size();
            let top = bounds.origin.y.as_f32();
            let bottom = top + bounds.size.height.as_f32();
            assert!(top >= 0., "toast bounds.top 应 ≥ 0，实际 {bounds:?}");
            assert!(
                bottom <= viewport.height.as_f32(),
                "toast 应完整落在视口内，实际 {bounds:?} viewport {viewport:?}"
            );
            assert!(
                bottom <= viewport.height.as_f32() - crate::shell::STATUS_BAR_HEIGHT,
                "toast 底边不得盖状态栏，实际 {bounds:?} viewport {viewport:?}"
            );
        })
        .expect("断言 toast bounds");
    }

    #[gpui_kit::test]
    fn semantic_badge_tokens_have_readable_contrast(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::apply_studio_theme(cx);
            let theme = cx.theme();
            for (name, bg, fg) in [
                ("danger", theme.danger, theme.danger_foreground),
                ("success", theme.success, theme.success_foreground),
                ("warning", theme.warning, theme.warning_foreground),
            ] {
                let ratio = contrast_ratio(bg, fg);
                assert!(ratio >= 4.5, "{name} 语义胶囊对比度不足：{ratio:.2} < 4.5");
            }
        });
    }

    #[test]
    fn soft_palettes_have_readable_contrast() {
        for (name, palette) in [
            ("soft_green", super::soft_green()),
            ("soft_amber", super::soft_amber()),
            ("soft_red", super::soft_red()),
            ("soft_accent", super::soft_accent()),
        ] {
            let ratio = contrast_ratio(palette.bg, palette.text);
            assert!(ratio >= 4.5, "{name} 胶囊对比度不足：{ratio:.2} < 4.5");
        }
    }

    #[gpui_kit::test]
    fn scrollbar_tokens_are_distinct_from_background(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::apply_studio_theme(cx);
            let theme = cx.theme();
            assert_ne!(theme.scrollbar_thumb, theme.background);
            assert_ne!(theme.scrollbar_thumb, theme.accent);
            assert_ne!(theme.scrollbar_thumb_hover, theme.background);
            assert!(theme.scrollbar_thumb.a > 0.5);
            assert!(theme.scrollbar_thumb_hover.a > 0.9);
        });
    }

    #[gpui_kit::test]
    fn platform_fonts_and_size_gradient_are_configured(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            super::apply_studio_theme(cx);
            let (expected_sans, expected_mono) = super::platform_font_families();
            let theme = cx.theme();
            assert_eq!(theme.font_family.as_ref(), expected_sans);
            assert!(
                theme.mono_font_family.as_ref() == expected_mono
                    || theme.mono_font_family.as_ref() == ".SystemUIFont",
                "等宽字体应为 {expected_mono}（无字体测试环境回落 .SystemUIFont），实际 {}",
                theme.mono_font_family
            );
            assert_eq!(super::FONT_SIZE_TITLE, 16.0);
            assert_eq!(super::FONT_SIZE_BODY, 13.5);
            assert_eq!(super::FONT_SIZE_META, 12.5);
            assert_eq!(super::FONT_SIZE_BADGE, 11.0);
        });
    }

    #[test]
    fn page_modules_carry_no_bare_hex_colors() {
        for path in page_sources() {
            let source = std::fs::read_to_string(&path).expect("读页面源码");
            let hits = bare_hex_hits(&source);
            assert!(
                hits.is_empty(),
                "页面模块 {} 不得写裸 hex 颜色，取色一律出自 theme.rs：{hits:?}",
                path.display()
            );
        }
    }
}
