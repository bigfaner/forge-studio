//! Markdown 中 mermaid 图块渲染走查。

use super::support::{
    select_skill,
    skills_state,
    experts_state,
    expert_catalog_source,
    skill_catalog_source,
    expect_mermaid_block_rendered,
    scenario,
    scenarios_on,
    click,
};


use forge_ui::experts_page::ExpertView;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillView;
use forge_ui::Studio;

use gpui_kit::{
    App, Window,
};

use crate::harness::{
    Scenario, Step, segment,
};
pub(super) fn scenarios() -> Vec<Scenario> {
    let expect_skills_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = skills_state(studio, cx);
        assert_eq!(state.view, SkillView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("to-design"));
    };
    let expect_experts_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = experts_state(studio, cx);
        assert_eq!(studio.current_page(), PageId::Experts);
        assert_eq!(state.view, ExpertView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("architect"));
    };
    let expect_run_tasks_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = skills_state(studio, cx);
        assert_eq!(state.view, SkillView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("run-tasks"));
    };
    let skills = vec![
        scenario(
            "diagrams-skills-mermaid",
            vec![
                select_skill("to-design"),
                click(
                    "技能视图分段切换 → Markdown 预览",
                    segment("skills-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_skills_mermaid_state)),
                expect_mermaid_block_rendered(skill_catalog_source("to-design")),
                Step::Snapshot("mermaid-flowchart"),
            ],
        ),
        scenario(
            "diagrams-skills-run-tasks",
            vec![
                select_skill("run-tasks"),
                click(
                    "技能视图分段切换 → Markdown 预览",
                    segment("skills-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_run_tasks_mermaid_state)),
                expect_mermaid_block_rendered(skill_catalog_source("run-tasks")),
                Step::Snapshot("mermaid-flowchart-run-tasks"),
            ],
        ),
    ];
    let experts = scenario(
        "diagrams-experts-mermaid",
        vec![
            Step::ExpectState(Box::new(expect_experts_mermaid_state)),
            expect_mermaid_block_rendered(expert_catalog_source("architect")),
            Step::Snapshot("mermaid-flowchart"),
        ],
    );
    let mut all = scenarios_on(PageId::Skills, skills);
    all.extend(scenarios_on(PageId::Experts, vec![experts]));
    all
}
