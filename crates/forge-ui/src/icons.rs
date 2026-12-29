use std::borrow::Cow;

use gpui_kit::assets::__private::{AssetSource, Result as AssetResult, SharedString};
use gpui_kit::component::Icon;
use gpui_kit::{Styled as _, px};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavIcon {
    Skills,
    Experts,
    Integrations,
    Mcp,
    Hooks,
    Overview,
    RoadmapXray,
    SpecDetail,
    Ledger,
    Collapse,
    Expand,
}

impl NavIcon {
    pub const ALL: [NavIcon; 11] = [
        Self::Skills,
        Self::Experts,
        Self::Integrations,
        Self::Mcp,
        Self::Hooks,
        Self::Overview,
        Self::RoadmapXray,
        Self::SpecDetail,
        Self::Ledger,
        Self::Collapse,
        Self::Expand,
    ];

    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Skills => "icons/skills.svg",
            Self::Experts => "icons/experts.svg",
            Self::Integrations => "icons/integrations.svg",
            Self::Mcp => "icons/mcp.svg",
            Self::Hooks => "icons/hooks.svg",
            Self::Overview => "icons/overview.svg",
            Self::RoadmapXray => "icons/roadmap-xray.svg",
            Self::SpecDetail => "icons/spec-detail.svg",
            Self::Ledger => "icons/ledger.svg",
            Self::Collapse => "icons/sidebar-collapse.svg",
            Self::Expand => "icons/sidebar-expand.svg",
        }
    }

    #[must_use]
    pub fn svg(self) -> Icon {
        Icon::default().path(self.path()).size(px(18.))
    }
}

impl From<NavIcon> for Icon {
    fn from(icon: NavIcon) -> Self {
        icon.svg()
    }
}

const NAV_ICON_ASSETS: &[(&str, &[u8])] = &[
    (
        "icons/skills.svg",
        include_bytes!("../assets/icons/skills.svg"),
    ),
    (
        "icons/experts.svg",
        include_bytes!("../assets/icons/experts.svg"),
    ),
    (
        "icons/integrations.svg",
        include_bytes!("../assets/icons/integrations.svg"),
    ),
    ("icons/mcp.svg", include_bytes!("../assets/icons/mcp.svg")),
    (
        "icons/hooks.svg",
        include_bytes!("../assets/icons/hooks.svg"),
    ),
    (
        "icons/overview.svg",
        include_bytes!("../assets/icons/overview.svg"),
    ),
    (
        "icons/roadmap-xray.svg",
        include_bytes!("../assets/icons/roadmap-xray.svg"),
    ),
    (
        "icons/spec-detail.svg",
        include_bytes!("../assets/icons/spec-detail.svg"),
    ),
    (
        "icons/ledger.svg",
        include_bytes!("../assets/icons/ledger.svg"),
    ),
    (
        "icons/sidebar-collapse.svg",
        include_bytes!("../assets/icons/sidebar-collapse.svg"),
    ),
    (
        "icons/sidebar-expand.svg",
        include_bytes!("../assets/icons/sidebar-expand.svg"),
    ),
];

/// 组件 chip 用的分支图标；gpui-kit 默认资源包未带，按 Lucide 原样补入。
pub const BRANCH_ICON: &str = "icons/git-branch.svg";

const WIDGET_ICON_ASSETS: &[(&str, &[u8])] = &[(
    BRANCH_ICON,
    include_bytes!("../assets/icons/git-branch.svg"),
)];

#[must_use]
pub fn branch_icon() -> Icon {
    Icon::default().path(BRANCH_ICON).size(px(12.))
}

#[derive(Debug)]
pub struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> AssetResult<Option<Cow<'static, [u8]>>> {
        NAV_ICON_ASSETS
            .iter()
            .chain(WIDGET_ICON_ASSETS)
            .find(|(name, _)| *name == path)
            .map_or_else(
                || gpui_kit::assets::Assets.load(path),
                |(_, bytes)| Ok(Some(Cow::Borrowed(*bytes))),
            )
    }

    fn list(&self, path: &str) -> AssetResult<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_icons_resolve_to_registered_project_assets() {
        for icon in NavIcon::ALL {
            assert!(
                NAV_ICON_ASSETS.iter().any(|(name, _)| *name == icon.path()),
                "{} 未登记为项目资源",
                icon.path()
            );
        }
    }

    #[test]
    fn nav_icon_paths_are_unique() {
        let mut paths: Vec<&str> = NavIcon::ALL.map(NavIcon::path).into_iter().collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), NavIcon::ALL.len());
    }

    #[test]
    fn branch_icon_resolves_from_project_assets_at_twelve_px() {
        let mut icon = branch_icon();
        assert_eq!(icon.style().size.width, Some(px(12.).into()));
        assert_eq!(icon.style().size.height, Some(px(12.).into()));
        let svg: &[u8] = include_bytes!("../assets/icons/git-branch.svg");
        assert_eq!(
            StudioAssets
                .load(BRANCH_ICON)
                .expect("项目资源加载失败")
                .as_deref(),
            Some(svg),
            "{BRANCH_ICON} 未登记为项目资源"
        );
    }

    #[test]
    fn nav_icon_renders_at_eighteen_px() {
        let mut icon = NavIcon::Skills.svg();
        assert_eq!(icon.style().size.width, Some(px(18.).into()));
        assert_eq!(icon.style().size.height, Some(px(18.).into()));
    }
}
