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
    Collapse,
    Expand,
}

impl NavIcon {
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Skills => "icons/skills.svg",
            Self::Experts => "icons/experts.svg",
            Self::Integrations => "icons/integrations.svg",
            Self::Mcp => "icons/mcp.svg",
            Self::Hooks => "icons/hooks.svg",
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
        "icons/sidebar-collapse.svg",
        include_bytes!("../assets/icons/sidebar-collapse.svg"),
    ),
    (
        "icons/sidebar-expand.svg",
        include_bytes!("../assets/icons/sidebar-expand.svg"),
    ),
];

#[derive(Debug)]
pub struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> AssetResult<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = NAV_ICON_ASSETS.iter().find(|(name, _)| *name == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        gpui_kit::assets::Assets.load(path)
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
        for icon in [
            NavIcon::Skills,
            NavIcon::Experts,
            NavIcon::Integrations,
            NavIcon::Mcp,
            NavIcon::Hooks,
            NavIcon::Collapse,
            NavIcon::Expand,
        ] {
            assert!(
                NAV_ICON_ASSETS.iter().any(|(name, _)| *name == icon.path()),
                "{} 未登记为项目资源",
                icon.path()
            );
        }
    }

    #[test]
    fn nav_icon_paths_are_unique() {
        let mut paths: Vec<&str> = [
            NavIcon::Skills,
            NavIcon::Experts,
            NavIcon::Integrations,
            NavIcon::Mcp,
            NavIcon::Hooks,
            NavIcon::Collapse,
            NavIcon::Expand,
        ]
        .map(NavIcon::path)
        .into_iter()
        .collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), 7);
    }

    #[test]
    fn nav_icon_renders_at_eighteen_px() {
        let mut icon = NavIcon::Skills.svg();
        assert_eq!(icon.style().size.width, Some(px(18.).into()));
        assert_eq!(icon.style().size.height, Some(px(18.).into()));
    }
}
