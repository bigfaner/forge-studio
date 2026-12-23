//! 导入对话框入口与结构走查（spec G2-01/02/03/14）。

use super::support::{click, click_sidebar, scenario};
use forge_ui::pages::PageId;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, ElementId, Window, px};

use crate::harness::{Scenario, Step, id, segment, settle_stable, settle_when};

fn visible(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::from(name.to_owned()))
        .is_some_and(|element| element.visible() && element.bounds().size.height > px(0.))
}

fn is_tab(index: usize, element: &gpui_kit::base::test_support::ElementSnapshot) -> bool {
    element.path().iter().any(|id| id.to_string() == "import-source")
        && element
            .path()
            .iter()
            .any(|id| matches!(id, ElementId::Integer(n) if *n == index as u64))
}

fn tab_registered(window: &Window, index: usize) -> bool {
    window.elements().iter().any(|element| is_tab(index, element))
}

fn tab_selected(window: &Window, index: usize) -> bool {
    window
        .elements()
        .iter()
        .any(|element| is_tab(index, element) && element.selected() == Some(true))
}

fn expect_entry(prefix: &'static str, tabs: usize) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(visible(window, &format!("{prefix}-url")), "URL 输入应在场");
        assert!(visible(window, &format!("{prefix}-hint")), "提示行应在场");
        assert!(
            window
                .try_find(ElementId::from(format!("{prefix}-pick-button")))
                .is_none(),
            "默认 URL 段不应渲染来源选择按钮"
        );
        assert!(tab_selected(window, 0), "默认应选中 URL 段");
        for index in 0..tabs {
            assert!(tab_registered(window, index), "Tab {index} 应注册");
        }
        assert!(
            !tab_registered(window, tabs),
            "分段应只有 {tabs} 个 Tab，不应有第 {} 个",
            tabs + 1
        );
        // 按钮行锚点与 dialog_footer_buttons 既有场景（skill-install 等）同构。
        assert!(visible(window, &format!("{prefix}-cancel")), "取消按钮应在场");
        assert!(visible(window, &format!("{prefix}-confirm")), "导入按钮应在场");
    }))
}

fn expect_tab(prefix: &'static str, index: usize, url_tab: bool) -> Step {
    Step::ExpectState(Box::new(move |_: &forge_ui::Studio, window: &Window, _: &App| {
        assert!(tab_selected(window, index), "第 {index} 段应处于选中态");
        if url_tab {
            assert!(visible(window, &format!("{prefix}-url")), "URL 输入应在场");
            assert!(
                window
                    .try_find(ElementId::from(format!("{prefix}-pick-button")))
                    .is_none(),
                "URL 段不应渲染来源选择按钮"
            );
        } else {
            assert!(
                visible(window, &format!("{prefix}-pick-button")),
                "来源选择按钮应在场"
            );
            assert!(
                window
                    .try_find(ElementId::from(format!("{prefix}-url")))
                    .is_none(),
                "文件/文件夹段不应渲染 URL 输入"
            );
        }
    }))
}

fn import_scenario() -> Scenario {
    let mut steps = click_sidebar(PageId::Skills);
    steps.extend(vec![
        click("技能页头「导入」按钮", id("skill-import")),
        settle_stable("技能页导入对话框入场收敛", "skill-import-url"),
        expect_entry("skill-import", 3),
        Step::Snapshot("skills-import-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            tab_selected(window, 1) && visible(window, "skill-import-pick-button")
        }),
        expect_tab("skill-import", 1, false),
        Step::Snapshot("skills-import-file"),
        click("分段：文件夹", segment("import-source", 2)),
        settle_when("文件夹段切换收敛", |_, window, _| {
            tab_selected(window, 2) && visible(window, "skill-import-pick-button")
        }),
        expect_tab("skill-import", 2, false),
        Step::Snapshot("skills-import-dir"),
        click("导入对话框取消", id("skill-import-cancel")),
        settle_when("技能页导入对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("skill-import-cancel"))
                .is_none()
        }),
    ]);
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend(vec![
        click("专家团页头「导入」按钮", id("expert-import")),
        settle_stable("专家团页导入对话框入场收敛", "expert-import-url"),
        expect_entry("expert-import", 2),
        Step::ExpectState(Box::new(|_: &forge_ui::Studio, window: &Window, _: &App| {
            assert!(
                !tab_registered(window, 2),
                "专家页对话框不应注册文件夹段 Tab"
            );
            assert!(
                window
                    .try_find(ElementId::from("expert-import-pick-button"))
                    .is_none(),
                "专家页默认 URL 段不应渲染来源选择按钮"
            );
        })),
        Step::Snapshot("experts-import-url"),
        click("分段：文件", segment("import-source", 1)),
        settle_when("文件段切换收敛", |_, window, _| {
            tab_selected(window, 1) && visible(window, "expert-import-pick-button")
        }),
        expect_tab("expert-import", 1, false),
        Step::Snapshot("experts-import-file"),
        click("导入对话框取消", id("expert-import-cancel")),
        settle_when("专家团页导入对话框关闭收敛", |_, window, _| {
            window
                .try_find(ElementId::from("expert-import-cancel"))
                .is_none()
        }),
    ]);
    scenario("import-dialog", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![import_scenario()]
}
