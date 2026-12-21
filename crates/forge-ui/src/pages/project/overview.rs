//! 概览页占位：本卡承载左树 TreeRail 的读面装配宿主（studio-shell-common 5.1）。
//! 页面正牌内容（决策卡 / 活动卡等）由后续卡实现；届时左树装配迁至壳级栏。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};

use crate::Studio;
use crate::catalog;
use crate::common::wire::{RowClickHandler, TreeRailModel, TreeRailState, TreeRowKey};
use crate::pages::project::tree_source::{forge_db_path, load_tree_rail};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;

#[derive(Debug)]
pub struct OverviewPage {
    rail: Entity<TreeRailState>,
    project_key: String,
    /// 临时硬编码（crates/forge-ui/src/pages/project/overview.rs，OverviewPage 字段）：
    /// 读模型注入接线在 4.6 落构造参数，届时本字段由页面组合根传入。
    reader: Arc<forge_dispatch::studio_read::SqliteStudioReader>,
}

/// 行键 → 导航目标：树内只上抛，不直接挂页。
#[must_use]
pub fn nav_target(key: &TreeRowKey) -> Option<NavTarget> {
    match key {
        TreeRowKey::Overview => Some(NavTarget::Overview),
        TreeRowKey::Ledger => Some(NavTarget::Ledger),
        TreeRowKey::Roadmap(slug) => Some(NavTarget::Roadmap { slug: slug.clone() }),
        TreeRowKey::Milestone { roadmap, id } => Some(NavTarget::Milestone {
            roadmap: roadmap.clone(),
            id: id.clone(),
        }),
        TreeRowKey::Spec { slug, .. } => Some(NavTarget::SpecDetail {
            slug: slug.clone(),
            view: SpecView::AcLink,
        }),
    }
}

impl OverviewPage {
    /// 左树读面装配：门面 `project_tree` 一次调用（4.6 换构造注入后此实现不变）。
    pub fn reload_tree(&mut self, cx: &mut Context<Self>) {
        let rail = self.rail.downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&reader, &project_key);
            rail.update(cx, |rail, cx| rail.set_model(model, cx)).ok();
        })
        .detach();
    }
}

impl Render for OverviewPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(self.rail.clone())
            .child(div().flex_1().min_w_0())
    }
}

impl EventEmitter<NavEvent> for OverviewPage {}

impl EventEmitter<ShellStatus> for OverviewPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<OverviewPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::new(forge_dispatch::studio_read::SqliteStudioReader::new(
        forge_db_path(&catalog::forge_home()),
    ));
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let Some(target) = nav_target(key) else {
                return;
            };
            page_weak
                .update(cx, |_, cx| {
                    cx.emit(NavEvent {
                        target,
                        selection: None,
                    });
                })
                .ok();
        });
        let rail = cx.new(|cx| TreeRailState::new(TreeRailModel::default(), on_row_click, cx));
        let rail_weak = rail.downgrade();
        let load_key = project_key.clone();
        let load_reader = Arc::clone(&reader);
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&load_reader, &load_key);
            rail_weak
                .update(cx, |rail, cx| rail.set_model(model, cx))
                .ok();
        })
        .detach();
        OverviewPage {
            rail,
            project_key,
            reader,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::nav_target;
    use crate::common::wire::TreeRowKey;
    use crate::pages::{NavTarget, SpecView};

    #[test]
    fn row_keys_map_to_nav_targets() {
        assert_eq!(nav_target(&TreeRowKey::Overview), Some(NavTarget::Overview));
        assert_eq!(nav_target(&TreeRowKey::Ledger), Some(NavTarget::Ledger));
        assert_eq!(
            nav_target(&TreeRowKey::Roadmap("rm".into())),
            Some(NavTarget::Roadmap { slug: "rm".into() })
        );
        assert_eq!(
            nav_target(&TreeRowKey::Milestone {
                roadmap: "rm".into(),
                id: "m1".into()
            }),
            Some(NavTarget::Milestone {
                roadmap: "rm".into(),
                id: "m1".into()
            })
        );
        assert_eq!(
            nav_target(&TreeRowKey::Spec {
                slug: "spec".into(),
                standalone: true
            }),
            Some(NavTarget::SpecDetail {
                slug: "spec".into(),
                view: SpecView::AcLink
            })
        );
    }
}
