//! 卡片 AC 折叠区与列窗口共用折叠件：默认前 5 条、尾部开关展开 / 收起，
//! 卡内与列窗口同一组件同一口径。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

pub const AC_PREVIEW_LIMIT: usize = 5;

#[derive(Debug)]
pub struct ExpandToggleFace<'a> {
    pub id: &'a str,
    pub hidden: usize,
    pub unit: &'a str,
}

#[must_use]
pub fn expand_toggle(
    face: &ExpandToggleFace<'_>,
    expanded: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
    let label = if expanded {
        SharedString::from("收起")
    } else {
        SharedString::from(format!("查看更多（还有 {} {}）", face.hidden, face.unit))
    };
    Button::new(SharedString::from(face.id))
        .ghost()
        .xsmall()
        .label(label)
        .on_click(move |_, window, cx| on_toggle(window, cx))
}

/// 卡内 AC 折叠列表：≤ 上限原样返回；超出按 `expanded` 放量或截断到上限。
#[must_use]
pub fn ac_card_list(
    rows: Vec<AnyElement>,
    expanded: bool,
    toggle_id: &str,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let Some(hidden) = rows.len().checked_sub(AC_PREVIEW_LIMIT).filter(|&h| h > 0) else {
        return rows;
    };
    let mut rendered: Vec<AnyElement> = if expanded {
        rows
    } else {
        rows.into_iter().take(AC_PREVIEW_LIMIT).collect()
    };
    let toggle = expand_toggle(
        &ExpandToggleFace {
            id: toggle_id,
            hidden,
            unit: "条",
        },
        expanded,
        on_toggle,
    );
    let slot_id = ElementId::from(SharedString::from(format!("{toggle_id}-slot")));
    rendered.push(
        h_flex() // 槽位截断点击冒泡：开关在卡内，不触发卡本体的「打开摘要弹窗」。
            .pt(px(2.))
            .child(
                div()
                    .id(slot_id)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(toggle),
            )
            .into_any_element(),
    );
    rendered
}

#[cfg(test)]
mod tests {
    // 结构守卫：透视页四列卡片 AC 区与列窗口折叠共用同一组件，任一处退回自拼即红。
    #[test]
    fn xray_columns_reference_the_shared_collapse_component() {
        let page = include_str!("../../pages/project/roadmap_xray.rs");
        assert!(
            page.contains("ac_card_list("),
            "四列卡片 AC 区应引用共用折叠组件 ac_card_list"
        );
        assert!(
            page.contains("expand_toggle("),
            "列窗口折叠应引用共用开关组件 expand_toggle"
        );
        for label in ["展开更多", "查看更多"] {
            assert!(
                !page.contains(label),
                "折叠文案应单源于共用组件，页面不得自带「{label}」"
            );
        }
    }
}
