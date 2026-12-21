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
    ledger,
    wire,
    scale,
    xray,
    milestone,
);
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
    ledger,
    overview,
    spec_detail,
    wire,
    scale,
);
