use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Styled as _, TestSupportExt as _, Window, canvas,
    div, px,
};

/// 按钮文案列全的字数上限（components.md §4 MultiSelect：≤26 字列全否则「a、b 等 n」）。
pub const MULTI_SELECT_LABEL_BUDGET: usize = 26;

/// 面板最大高的保底值：视口剩余 − 24 不低于 160。
const MULTI_SELECT_MIN_MAX_H: f32 = 160.0;

/// 面板最大高固定扣减：popover 触发间距与按钮行余量。
const PANEL_HEIGHT_OVERHEAD: f32 = 24.0;

/// popover 表面自带 p_3：内容宽度 = 按钮宽 − 24 才能等宽。
const POPOVER_SURFACE_PADDING: f32 = 24.0;

#[derive(Clone, Debug)]
pub struct MultiSelectItem {
    pub key: SharedString,
    pub label: SharedString,
    pub count: usize,
}

/// 触发按钮文案：未选「全部」；选中名拼接不超预算列全，超了「a、b 等 n」。
#[must_use]
pub fn multi_select_label(
    items: &[MultiSelectItem],
    selected: &BTreeSet<SharedString>,
) -> SharedString {
    if selected.is_empty() {
        return "全部".into();
    }
    let names: Vec<&str> = items
        .iter()
        .filter(|item| selected.contains(&item.key))
        .map(|item| item.label.as_ref())
        .collect();
    let joined = names.join("、");
    if joined.chars().count() <= MULTI_SELECT_LABEL_BUDGET {
        return joined.into();
    }
    let head = names.iter().take(2).copied().collect::<Vec<_>>().join("、");
    SharedString::from(format!("{head} 等 {}", names.len()))
}

type BoundsSlot = Rc<RefCell<Option<Bounds<Pixels>>>>;

type OnChange = Rc<dyn Fn(BTreeSet<SharedString>, &mut Window, &mut App)>;

/// 按 id 持久的 bounds 槽：组件函数每帧重建元素，槽必须跨帧存活，
/// 弹层内容（先于画布落墨构建）读到的才是上一帧真实布局。
fn bounds_slot_for(id: &'static str) -> BoundsSlot {
    thread_local! {
        static SLOTS: RefCell<std::collections::HashMap<String, BoundsSlot>> =
            RefCell::new(std::collections::HashMap::new());
    }
    SLOTS.with(|slots| {
        let mut slots = slots.borrow_mut();
        Rc::clone(
            slots
                .entry(id.to_string())
                .or_insert_with(|| Rc::new(RefCell::new(None))),
        )
    })
}

/// 记录所在容器 bounds 的透明画布：面板宽与最大高只认上一帧真实布局。
fn bounds_recorder(slot: &BoundsSlot) -> impl IntoElement + use<> {
    let slot = Rc::clone(slot);
    canvas(
        move |_, _, _| {},
        move |bounds, (), _, _| *slot.borrow_mut() = Some(bounds),
    )
    .absolute()
    .inset_0()
}

/// 多选下拉（components.md §4）：Popover + Button + Checkbox 列表。
/// 首项「全部」勾选即清空选择；勾选即生效、点外关闭；面板与按钮等宽。
pub fn multi_select(
    id: &'static str,
    width: Pixels,
    items: &[MultiSelectItem],
    selected: &BTreeSet<SharedString>,
    on_change: impl Fn(BTreeSet<SharedString>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_change: OnChange = Rc::new(on_change);
    let label = multi_select_label(items, selected);
    let wrap_bounds: BoundsSlot = bounds_slot_for(id);
    let panel_bounds = Rc::clone(&wrap_bounds);
    let wrap_id = ElementId::from(SharedString::from(format!("{id}-wrap")));
    let button_id = ElementId::from(SharedString::from(format!("{id}-btn")));
    let panel = Popover::new(id)
        .trigger(
            Button::new(button_id)
                .outline()
                .small()
                .w_full()
                .label(label),
        )
        .content({
            let items = items.to_vec();
            let selected = selected.clone();
            let on_change = Rc::clone(&on_change);
            move |_, window, cx| {
                panel_content(id, &items, &selected, &on_change, &panel_bounds, window, cx)
            }
        });

    div()
        .id(wrap_id)
        .test_support()
        .relative()
        .w(width)
        .child(panel)
        .child(bounds_recorder(&wrap_bounds))
}

fn panel_content(
    id: &'static str,
    items: &[MultiSelectItem],
    selected: &BTreeSet<SharedString>,
    on_change: &OnChange,
    wrap_bounds: &BoundsSlot,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let theme = cx.theme();
    let wrap = wrap_bounds.borrow().as_ref().copied();
    let (panel_width, max_h) = match wrap {
        Some(bounds) => (
            (bounds.size.width - px(POPOVER_SURFACE_PADDING)).max(px(0.)),
            (window.viewport_size().height - bounds.bottom() - px(PANEL_HEIGHT_OVERHEAD))
                .as_f32()
                .max(MULTI_SELECT_MIN_MAX_H),
        ),
        None => (px(0.), MULTI_SELECT_MIN_MAX_H),
    };
    let all_id = ElementId::from(SharedString::from(format!("{id}-all")));
    let list_id = ElementId::from(SharedString::from(format!("{id}-list")));
    let toggle_to = |next: BTreeSet<SharedString>| {
        let on_change = Rc::clone(on_change);
        move |_: &bool, window: &mut Window, cx: &mut App| on_change(next.clone(), window, cx)
    };
    let all_row = Checkbox::new(all_id)
        .label("全部")
        .checked(selected.is_empty())
        .on_click(toggle_to(BTreeSet::new()));
    let option_rows = items.iter().map(|item| {
        let checked = selected.contains(&item.key);
        let id = ElementId::from(SharedString::from(format!("{id}-item-{}", item.key)));
        let mut next = selected.clone();
        if checked {
            next.remove(&item.key);
        } else {
            next.insert(item.key.clone());
        }
        Checkbox::new(id)
            .label(SharedString::from(format!(
                "{} ({})",
                item.label, item.count
            )))
            .checked(checked)
            .on_click(toggle_to(next))
    });
    v_flex()
        .id(ElementId::from(SharedString::from(format!("{id}-panel"))))
        .test_support()
        .w(panel_width)
        .max_h(px(max_h))
        .gap(px(2.))
        .child(all_row)
        .child(div().h(px(1.)).w_full().bg(theme.border))
        .child(
            v_flex()
                .id(list_id)
                .overflow_y_scrollbar()
                .gap(px(2.))
                .children(option_rows),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, label: &str) -> MultiSelectItem {
        MultiSelectItem {
            key: key.into(),
            label: label.into(),
            count: 1,
        }
    }

    fn keys(keys: &[&str]) -> BTreeSet<SharedString> {
        keys.iter().map(|key| SharedString::from(*key)).collect()
    }

    #[test]
    fn label_reads_all_when_nothing_selected() {
        let items = vec![item("a", "类型A")];
        assert_eq!(multi_select_label(&items, &keys(&[])), "全部");
    }

    #[test]
    fn label_lists_every_selection_within_budget() {
        let items = vec![item("a", "类型A"), item("b", "类型B"), item("c", "类型C")];
        assert_eq!(
            multi_select_label(&items, &keys(&["a", "c"])),
            "类型A、类型C"
        );
    }

    #[test]
    fn label_falls_back_to_first_two_and_total_when_over_budget() {
        let items: Vec<MultiSelectItem> = (0..10)
            .map(|i| item(&format!("k{i}"), &format!("类型名称{i:02}长标签")))
            .collect();
        let label = multi_select_label(&items, &keys(&["k0", "k1", "k2", "k3", "k4", "k5"]));
        assert_eq!(label, "类型名称00长标签、类型名称01长标签 等 6");
    }

    #[test]
    fn label_budget_boundary_lists_full_when_exactly_26_chars() {
        let long = "字".repeat(12);
        let items = vec![item("a", &long), item("b", &long)];
        let label = multi_select_label(&items, &keys(&["a", "b"]));
        assert_eq!(label, format!("{long}、{long}"));
    }
}
