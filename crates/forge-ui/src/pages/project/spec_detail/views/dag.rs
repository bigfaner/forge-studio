use super::super::*;
use gpui_kit::component::scroll::ScrollableElement as _;

impl SpecDetailPage {
    /// DAG 视图画布装配（ui-usage §3.3）：节点点击同 AC 连线写任务详情弹窗目标。
    pub(in super::super) fn sync_dag(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.spec.as_ref() else {
            self.dag_wire = None;
            self.dag_task_ids.clear();
            return;
        };
        let DagWire { model, task_ids } = dag_task_wire(card);
        self.dag_task_ids = task_ids;
        let page = cx.entity().downgrade();
        let on_click: NodeClickHandler = Rc::new(move |node, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(task_id) = page.dag_task_ids.get(&node).cloned()
                    && page.task_dialog_target.as_deref() != Some(task_id.as_str())
                {
                    page.task_dialog_target = Some(task_id);
                    cx.notify();
                }
            })
            .ok();
        });
        if let Some(dag) = self.dag_wire.as_ref() {
            dag.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            dag.update(cx, |canvas, cx| {
                canvas.set_vertical_dag(true, cx);
                canvas.set_model(model, Kinship::default(), cx);
            });
        } else {
            let dag = cx.new(|cx| {
                let mut canvas = WireCanvasState::new(model, cx);
                canvas.set_vertical_dag(true, cx);
                canvas
            });
            dag.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            self.dag_wire = Some(dag);
        }
    }
}

/// DAG 视图体：画布按内容宽居中，窄屏由底部主题横向滚动条承接。
pub(in super::super) fn dag_body(dag: &Entity<WireCanvasState>, cx: &App) -> AnyElement {
    let content_width = dag.read(cx).dag_content_width();
    div()
        .id("sd-view-dag")
        .test_support()
        .w_full()
        .py(px(16.))
        .px(px(14.))
        .child(
            div()
                .id("sd-dag-scroll")
                .test_support()
                .w_full()
                .overflow_x_scrollbar()
                .child(div().w(px(content_width)).mx_auto().child(dag.clone())),
        )
        .into_any_element()
}
