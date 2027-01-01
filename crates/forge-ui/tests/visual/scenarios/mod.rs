//! 走查场景骨架：清单同时生成模块声明与 all()，清单顺序即执行顺序。新增场景文件只需在清单加一个名字。

#![cfg(test)]

mod support;

macro_rules! scenario_modules {
    ($($module:ident),* $(,)?) => {
        $(mod $module;)*
        pub(crate) fn all() -> Vec<Scenario> {
            let mut scenarios = Vec::new();
            $(scenarios.extend($module::scenarios());)*
            scenarios
        }
    };
}

use crate::harness::Scenario;

scenario_modules!(
    titlebar,
    shell,
    project_switch,
    skills,
    experts,
    diagrams,
    integration,
    integration_builtin,
    integration_pi_opencode_rows,
    sidebar,
    mcp,
    hooks,
    skills_edit,
    theme_components,
    list_capacity,
    presets,
    doc_dialog,
    node_dialog,
    transition_dialog,
    tree_rail,
    overview,
    schedule,
    spec_detail,
    ledger,
    three_state,
    wire,
    scale,
    scope_bar,
    xray,
    milestone,
    import_dialog,
    import_hidden_windows,
    import_public,
    commit_detail,
    scope_delete_cascade,
    settings,
    keyboard,
    design_parity,
);
