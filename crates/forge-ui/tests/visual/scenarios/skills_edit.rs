//! 能力编辑走查：技能新建/编辑、安装报告、保存与开关 toast、文件树导航。

use super::support::{
    assert_preset_label,
    click_sidebar,
    select_skill,
    settle_dialog_stable,
    page_of, 
    skills_state, 
    scenario, 
    scenarios_on,
    click, 
    WALK_SKILL, 
    capability_home, 
    preset_walk_skill,
    scroll_list,
};


use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::skills_page::{SkillView, SkillsPage};
use forge_ui::Studio;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Entity, Window, point, px,
};

use crate::harness::{
    Rgb, Scenario, Step,
    expect_pixel, id, segment, settle_stable, settle_when,
};

/// 主题 switch.background = #d4d8df：关闭态轨道应为可辨灰底。
const TRACK_GRAY: Rgb = (0xd4, 0xd8, 0xdf);
fn edit_new_skill_scenario() -> Scenario {
    scenario(
        "edit-new-skill",
        vec![
            click("新建技能按钮", id("skill-new")),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                let edit = skills_state(studio, cx)
                    .edit
                    .as_ref()
                    .expect("点新建技能应进入编辑态");
                assert!(edit.is_new);
                assert_eq!(edit.name, "");
            })),
            Step::Snapshot("edit-new"),
            settle_when("名称校验错误行出现", |_, window, _| {
                window
                    .try_find(ElementId::from("skill-name-error"))
                    .is_some()
            }),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_preset_label(
                    window,
                    "skill-name-error",
                    "名称只能用小写字母、数字与连字符",
                );
            })),
        ],
    )
}

fn expect_walk_skill_selected(studio: &Studio, _: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.selected.as_deref(), Some(WALK_SKILL));
    let entry = catalog::skills()
        .into_iter()
        .find(|entry| entry.name == WALK_SKILL)
        .expect("预置技能应出现在列表");
    assert_eq!(entry.origin, catalog::Origin::Custom);
}

fn expect_existing_edit_draft(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于既有技能编辑态");
    assert!(!edit.is_new);
    assert_eq!(edit.name, WALK_SKILL);
}

/// 既有技能编辑：夹具预置在导航前——页面快照读面不观察导航后的盘外写入
/// （同 skills.rs preset_toast_skill 范式）。
fn edit_existing_skill_scenario() -> Scenario {
    let mut steps = vec![preset_walk_skill()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        select_skill(WALK_SKILL),
        // 全量下正本清单含批内其他场景条目，walk-skill 行在折叠线下——滚动列表
        // 入视口再点行内开关（折叠线下元素收不到点击，见 tests/AGENTS.md）。
        scroll_list("skill-list"),
        Step::ExpectState(Box::new(expect_walk_skill_selected)),
        click("详情头编辑按钮", id("skill-edit-walk-skill")),
        Step::ExpectState(Box::new(expect_existing_edit_draft)),
        Step::Snapshot("edit-existing-source"),
        click(
            "编辑态视图分段 → Markdown 预览",
            segment("skill-edit-seg", 1),
        ),
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            assert_eq!(skills_state(studio, cx).view, SkillView::MarkdownPreview);
        })),
        Step::Snapshot("edit-existing-markdown-preview"),
    ]);
    scenario("edit-existing-skill", steps)
}

fn install_toast_scenario() -> Scenario {
    let expected_agents = std::rc::Rc::new(std::cell::RefCell::new(None));
    let mut steps = vec![preset_walk_skill()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
            select_skill(WALK_SKILL),
            settle_dialog_stable("详情头装配到所选技能", "skill-install-walk-skill"),
            scroll_list("skill-list"),
            click("技能安装按钮", id("skill-install-walk-skill")),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    skills_state(studio, cx).install_pick.is_some(),
                    "点安装应进入 Agent 多选态"
                );
            })),
            Step::Snapshot("install-dialog"),
            settle_stable("安装对话框入场收敛", "skill-install-opt-0"),
            click("勾选首个 Agent", id("skill-install-opt-0")),
            click("勾选第二个 Agent", id("skill-install-opt-1")),
            Step::ExpectState(Box::new({
                let expected_agents = std::rc::Rc::clone(&expected_agents);
                move |studio: &Studio, _: &Window, cx: &App| {
                    let selected = skills_state(studio, cx)
                        .install_pick
                        .as_ref()
                        .expect("确认安装前应保持多选态")
                        .selected
                        .len();
                    *expected_agents.borrow_mut() = Some(selected);
                }
            })),
            click("确认安装", id("skill-install-confirm")),
            settle_when("安装结果 toast", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
                let state = skills_state(studio, cx);
                assert!(
                    !state.busy && state.install_pick.is_none(),
                    "确认安装后对话框关闭且写径收敛"
                );
            })),
            Step::Snapshot("install-report"),
    ]);
    scenario("install-report", steps)
}

fn skills_save_toast_scenario() -> Scenario {
    scenario(
        "skills-save-toast",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            scroll_list("skill-list"),
            click("详情头编辑按钮", id("skill-edit-walk-skill")),
            Step::ExpectState(Box::new(expect_existing_edit_draft)),
            click("保存按钮", id("skill-save")),
            settle_when("保存 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
                let state = skills_state(studio, cx);
                assert!(
                    !state.busy && state.edit.is_none(),
                    "保存结果应走 toast，编辑态收敛"
                );
                assert!(
                    !window.find_all(ElementId::from("notification")).is_empty(),
                    "保存动作应有 toast 在场（文案由 saved_message 单测钉住）"
                );
            })),
            Step::Snapshot("save-toast"),
        ],
    )
}

fn catalog_entry(name: &str) -> catalog::Entry {
    catalog::skills()
        .into_iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("技能 {name} 应出现在列表"))
}

/// 与 harness::frame 同一重绘口径：TEXTS 只保留最后一帧的绘制文本，
/// 断言前必须先重绘，toast/状态胶囊文本才进 test_support 文本面。
fn repaint() -> Step {
    Step::Act {
        describe: "重绘当前帧",
        action: Box::new(|_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }),
    }
}

/// ①⑤ 切换开关后三处（列表落盘状态 / 详情头状态胶囊 / toast）同词表值；
/// ③ 关闭态开关轨道元素在场。
fn skills_toggle_consistency_scenario() -> Scenario {
    scenario(
        "skills-toggle-consistency",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            // 全量下正本清单含批内其他场景条目，walk-skill 行折叠线下且滚轮对该
            // 滚动容器不可靠——经页头搜索过滤收敛到目标行再点行内开关。
            click("页头搜索技能输入框", id("skills-search-input")),
            Step::Keystrokes { text: "walk" },
            settle_when("搜索过滤收敛（目标行行内开关入场）", |_, window, _| {
                window
                    .try_find(ElementId::from("skill-toggle-walk-skill"))
                    .is_some_and(|el| el.visible())
            }),
            settle_stable("详情头启用开关入场收敛", "skill-toggle-walk-skill"),
            click("自定义技能启用开关", id("skill-toggle-walk-skill")),
            settle_when("启用 toast 到场（批内负载下写径回流先行收敛锚）", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            settle_when("落盘状态收敛为禁用", |_, _, _| {
                !catalog_entry(WALK_SKILL).enabled
            }),
            repaint(),
            Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
                assert!(
                    !skills_state(studio, cx).busy,
                    "启用结果应走 toast，写径收敛"
                );
                assert!(
                    !window.find_all(ElementId::from("notification")).is_empty(),
                    "禁用动作应有 toast 在场（文案由 enabled_message 单测钉住）"
                );
                assert_preset_label(window, "skill-status-walk-skill", "已禁用");
                // 关闭态轨道几何：small Switch 无标签时元素即轨道本体（28x16）。
                // debug_selector 仅在 gpui-kit 自测启用，这里按元素几何 + 像素探针取证。
                let toggle = window
                    .find(ElementId::from("skill-toggle-walk-skill"))
                    .bounds();
                assert!(
                    (px(26.)..=px(30.)).contains(&toggle.size.width)
                        && (px(14.)..=px(18.)).contains(&toggle.size.height),
                    "关闭态开关应为实底轨道而非悬空滑块，实测 {toggle:?}"
                );
            })),
            Step::Act {
                describe: "关闭态轨道像素探针（右侧内缘取灰底）",
                action: Box::new(|_, window, cx| {
                    let toggle = window
                        .find(ElementId::from("skill-toggle-walk-skill"))
                        .bounds();
                    let probe = point(
                        toggle.right() - px(4.),
                        toggle.origin.y + toggle.size.height / 2.,
                    );
                    expect_pixel(window, cx, probe, TRACK_GRAY);
                }),
            },
            Step::Snapshot("toggle-disabled"),
            click("自定义技能启用开关", id("skill-toggle-walk-skill")),
            settle_when("落盘状态收敛为启用", |_, _, _| {
                catalog_entry(WALK_SKILL).enabled
            }),
            repaint(),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    !window.find_all(ElementId::from("notification")).is_empty(),
                    "启用动作应有 toast 在场"
                );
                assert_preset_label(window, "skill-status-walk-skill", "已启用");
            })),
            Step::Snapshot("toggle-enabled"),
        ],
    )
}

/// ② 详情头状态文案与行尾动作按钮分置：bounds 不相交。
fn skill_head_status_bounds_scenario() -> Scenario {
    scenario(
        "skill-head-status-bounds",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            repaint(),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                let status = window
                    .find(ElementId::from("skill-status-walk-skill"))
                    .bounds();
                let install = window
                    .find(ElementId::from("skill-install-walk-skill"))
                    .bounds();
                let disjoint_x = status.right() <= install.left() + px(1.)
                    || install.right() <= status.left() + px(1.);
                let disjoint_y = status.bottom() <= install.top() + px(1.)
                    || install.bottom() <= status.top() + px(1.);
                assert!(
                    disjoint_x || disjoint_y,
                    "详情头状态文案与按钮 bounds 不应相交：status {status:?} install {install:?}"
                );
            })),
            Step::Snapshot("head-status-bounds"),
        ],
    )
}

fn skills_toggle_toast_scenario() -> Scenario {
    skills_toggle_consistency_scenario()
}

fn skills_page(studio: &Studio) -> Entity<SkillsPage> {
    page_of(studio, PageId::Skills)
        .downcast::<SkillsPage>()
        .unwrap_or_else(|_| panic!("技能页视图类型不符"))
}

fn write_refs_note() -> Step {
    Step::Act {
        describe: "预置技能子目录文件",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("capabilities")
                .join("skills")
                .join(WALK_SKILL)
                .join("refs");
            std::fs::create_dir_all(&dir).expect("创建 refs 目录");
            std::fs::write(dir.join("notes.md"), "# notes\n").expect("写入 notes.md");
        }),
    }
}

fn tree_ids(studio: &Studio, cx: &App, edit: bool) -> Vec<String> {
    let page = skills_page(studio);
    let tree = if edit {
        page.read(cx).edit_tree().clone()
    } else {
        page.read(cx).view_tree().clone()
    };
    let state = tree.read(cx);
    let mut ids = Vec::new();
    let mut ix = 0;
    while let Some(entry) = state.entry(ix) {
        ids.push(entry.item().id.to_string());
        ix += 1;
    }
    ids
}

fn expect_tree_default_expanded(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    assert_eq!(edit.active.display().to_string(), "SKILL.md");
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("SKILL.md".into()),
        "编辑态文件树默认应选中 SKILL.md"
    );
    assert_eq!(
        tree_ids(studio, cx, true),
        ["SKILL.md", "refs", "refs/notes.md"],
        "默认全展开：目录与子文件应同时以平铺条目在场"
    );
    assert!(tree.entry(1).is_some_and(TreeEntry::is_expanded));
}

fn expect_tree_selection_moved(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    assert_eq!(
        edit.active.display().to_string(),
        "SKILL.md",
        "键入 down 后页面草稿应跟随树选中项回到 SKILL.md"
    );
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("SKILL.md".into())
    );
}

fn expect_tree_click_selects_file(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        edit.active.display().to_string(),
        "refs/notes.md",
        "点击子文件行应同步草稿活动文件"
    );
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs/notes.md".into())
    );
}

fn expect_tree_collapsed(studio: &Studio, _: &Window, cx: &App) {
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs".into()),
        "点击目录行应选中该目录"
    );
    assert!(
        tree.entry(1).is_some_and(TreeEntry::is_folder) && tree.entry(2).is_none(),
        "点击目录行应折叠子文件：refs 之后不应再有可见条目"
    );
}

fn expect_tree_expanded(studio: &Studio, _: &Window, cx: &App) {
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs".into())
    );
    assert!(
        tree.entry(1).is_some_and(TreeEntry::is_expanded)
            && tree
                .entry(2)
                .is_some_and(|entry| entry.item().id.as_str() == "refs/notes.md"),
        "键入 right 应重新展开 refs 目录"
    );
}

fn file_tree_nav_scenario() -> Scenario {
    // 夹具预置在导航前——页面快照读面不观察导航后的盘外写入
    // （同 edit-existing-skill 范式）。
    let mut steps = vec![write_refs_note(), preset_walk_skill()];
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        select_skill(WALK_SKILL),
        // 全量下正本清单含批内其他场景条目，walk-skill 行在折叠线下——滚动列表
        // 入视口再点行内开关（折叠线下元素收不到点击，见 tests/AGENTS.md）。
        scroll_list("skill-list"),
        click("详情头编辑按钮", id("skill-edit-walk-skill")),
        Step::ExpectState(Box::new(expect_existing_edit_draft)),
        Step::ExpectState(Box::new(expect_tree_default_expanded)),
        click("文件树子文件行", id("file-tree-refs/notes.md")),
        Step::ExpectState(Box::new(expect_tree_click_selects_file)),
        Step::Keystrokes { text: "down" },
        Step::ExpectState(Box::new(expect_tree_selection_moved)),
        click("文件树目录行", id("file-tree-refs")),
        Step::ExpectState(Box::new(expect_tree_collapsed)),
        Step::Keystrokes { text: "right" },
        Step::ExpectState(Box::new(expect_tree_expanded)),
        Step::Snapshot("file-tree-nav"),
    ]);
    scenario("skills-file-tree-nav", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    scenarios_on(
        PageId::Skills,
        vec![
            edit_new_skill_scenario(),
            install_toast_scenario(),
            skill_head_status_bounds_scenario(),
            skills_save_toast_scenario(),
            skills_toggle_toast_scenario(),
        ],
    )
    .into_iter()
    .chain([edit_existing_skill_scenario(), file_tree_nav_scenario()])
    .collect()
}
