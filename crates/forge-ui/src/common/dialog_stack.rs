use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{AnyElement, App, Global, IntoElement, Styled as _, Window};

pub type DialogReopen = Box<dyn FnOnce(&mut Window, &mut App) + 'static>;

pub struct FrameStack<F> {
    frames: Vec<F>,
    popping: bool,
}

pub type DialogStack = FrameStack<DialogReopen>;

impl<F> Default for FrameStack<F> {
    fn default() -> Self {
        Self {
            frames: Vec::new(),
            popping: false,
        }
    }
}

impl Global for DialogStack {}

impl<F> std::fmt::Debug for FrameStack<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialogStack")
            .field("depth", &self.frames.len())
            .field("popping", &self.popping)
            .finish()
    }
}

impl<F> FrameStack<F> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_value(&mut self, frame: F) {
        self.frames.push(frame);
    }

    pub fn pop(&mut self) -> Option<F> {
        self.frames.pop()
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }
}

impl DialogStack {
    pub fn push(&mut self, reopen: impl FnOnce(&mut Window, &mut App) + 'static) {
        self.push_value(Box::new(reopen));
    }
}

pub fn push_frame(cx: &mut App, reopen: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.default_global::<DialogStack>().push(reopen);
}

#[must_use]
pub fn has_back(cx: &App) -> bool {
    cx.try_global::<DialogStack>()
        .is_some_and(|stack| !stack.is_empty())
}

pub fn clear_in(cx: &mut App) {
    if cx.has_global::<DialogStack>() {
        cx.global_mut::<DialogStack>().clear();
    }
}

pub fn clear_if_not_popping(cx: &mut App) {
    if cx.has_global::<DialogStack>() {
        let stack = cx.global_mut::<DialogStack>();
        if !stack.popping {
            stack.clear();
        }
    }
}

pub fn try_pop(window: &mut Window, cx: &mut App) -> bool {
    if !cx.has_global::<DialogStack>() {
        return false;
    }
    let Some(reopen) = cx.global_mut::<DialogStack>().pop() else {
        return false;
    };
    cx.global_mut::<DialogStack>().popping = true;
    if window.has_active_dialog(cx) {
        window.close_dialog(cx);
    }
    cx.global_mut::<DialogStack>().popping = false;
    reopen(window, cx);
    true
}

#[must_use]
pub fn back_button(cx: &App) -> Option<AnyElement> {
    if !has_back(cx) {
        return None;
    }
    Some(
        Button::new("dialog-back")
            .xsmall()
            .ghost()
            .flex_shrink_0()
            .label("←")
            .tooltip("返回")
            .on_click(|_, window, cx| {
                try_pop(window, cx);
            })
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Context, IntoElement, Render, TestAppContext, Window, div};

    use super::{
        DialogStack, FrameStack, back_button, clear_if_not_popping, clear_in, has_back, push_frame,
        try_pop,
    };

    struct StackProbe;

    impl Render for StackProbe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn pure_frame_stack_lifo_and_clear() {
        let mut stack: FrameStack<Box<dyn FnOnce()>> = FrameStack::new();
        assert_eq!(stack.len(), 0);
        assert!(stack.is_empty());
        assert!(stack.pop().is_none());

        let order = Rc::new(RefCell::new(Vec::new()));
        let o1 = Rc::clone(&order);
        stack.push_value(Box::new(move || o1.borrow_mut().push(1)));
        let o2 = Rc::clone(&order);
        stack.push_value(Box::new(move || o2.borrow_mut().push(2)));

        assert_eq!(stack.len(), 2);

        let first = stack.pop().expect("first popped frame");
        first();
        assert_eq!(*order.borrow(), vec![2]);
        assert_eq!(stack.len(), 1);

        let second = stack.pop().expect("second popped frame");
        second();
        assert_eq!(*order.borrow(), vec![2, 1]);
        assert_eq!(stack.len(), 0);
        assert!(stack.is_empty());
        assert!(stack.pop().is_none());

        stack.push_value(Box::new(|| {}));
        stack.push_value(Box::new(|| {}));
        assert_eq!(stack.len(), 2);
        stack.clear();
        assert_eq!(stack.len(), 0);
        assert!(stack.is_empty());
        assert!(stack.pop().is_none());
    }

    #[gpui_kit::test]
    fn try_pop_invokes_frame_and_controls_back_button(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            crate::theme::apply_studio_theme(cx);
        });
        let reopened = Rc::new(Cell::new(0_u32));
        let window_cx = cx.add_window(|window, cx| {
            let view = cx.new(|_| StackProbe);
            gpui_kit::component::Root::new(view, window, cx)
        });

        cx.update_window(window_cx.into(), |_, window, cx| {
            assert!(!has_back(cx));
            assert!(back_button(cx).is_none());
            assert!(!try_pop(window, cx));

            let hit = Rc::clone(&reopened);
            push_frame(cx, move |_, _| {
                hit.set(hit.get() + 1);
            });
            assert!(has_back(cx));
            let _btn = back_button(cx).expect("back button");

            assert!(try_pop(window, cx));
            assert_eq!(reopened.get(), 1);
            assert!(!has_back(cx));
            assert!(back_button(cx).is_none());

            push_frame(cx, |_, _| {});
            clear_if_not_popping(cx);
            assert!(!has_back(cx));

            push_frame(cx, |_, _| {});
            clear_in(cx);
            assert!(!has_back(cx));
        })
        .expect("update window");
    }

    #[gpui_kit::test]
    fn try_pop_unwinds_in_lifo_order_and_respects_popping_guard(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            crate::theme::apply_studio_theme(cx);
        });
        let window_cx = cx.add_window(|window, cx| {
            let view = cx.new(|_| StackProbe);
            gpui_kit::component::Root::new(view, window, cx)
        });

        cx.update_window(window_cx.into(), |_, window, cx| {
            clear_in(cx);
            clear_if_not_popping(cx);
            assert!(!has_back(cx));
            assert!(!try_pop(window, cx));

            let order = Rc::new(RefCell::new(Vec::new()));
            let o1 = Rc::clone(&order);
            push_frame(cx, move |_, _| o1.borrow_mut().push(1));
            let o2 = Rc::clone(&order);
            push_frame(cx, move |_, _| o2.borrow_mut().push(2));

            assert!(has_back(cx));
            assert!(try_pop(window, cx));
            assert_eq!(*order.borrow(), vec![2]);
            assert!(has_back(cx));

            assert!(try_pop(window, cx));
            assert_eq!(*order.borrow(), vec![2, 1]);
            assert!(!has_back(cx));
            assert!(!try_pop(window, cx));

            push_frame(cx, |_, _| {});
            cx.global_mut::<DialogStack>().popping = true;
            clear_if_not_popping(cx);
            assert!(has_back(cx));

            cx.global_mut::<DialogStack>().popping = false;
            clear_if_not_popping(cx);
            assert!(!has_back(cx));
        })
        .expect("update window");
    }
}
