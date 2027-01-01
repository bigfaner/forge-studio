use chrono::Utc;
use forge_agents::install::{AssetEnv, ExpertRef, SkillRef};
use forge_agents::{Agent, CapabilityKind, Scope};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, SharedString, Window, point, px};

use super::support::{
    FILTER_BAR, click, filter_tab_present, filter_tab_text, observed, pick_agent,
    rendered_entry_names, rendered_row_ix, scenario, scenarios_on, texts,
};
use crate::harness::{Anchor, Scenario, Step, settle_when};

const PI_SKILLS: [&str; 2] = ["grilling", "to-tasks"];
const PI_EXPERTS: [&str; 2] = ["ui-craftsman", "forge-worker"];
const OC_FORGE_SKILL: &str = "grilling";
const OC_SKILL: &str = "ext-oc-skill";
const OC_EXPERT: &str = "ext-oc-agent";
const OC_BUILTIN_ROWS: [&str; 6] = ["opencode", "report", "build", "explore", "general", "plan"];

fn clear_agent_dirs() -> Step {
    Step::Act {
        describe: "清理隔离目录中的 Pi / OpenCode 产物",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            for dir in [home.join(".pi"), home.join(".config").join("opencode")] {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).expect("清理 Pi / OpenCode 目录");
                }
            }
        }),
    }
}

fn install_user_builtin(agent: Agent, kind: CapabilityKind, name: &str) {
    let user_root = catalog::user_root();
    let home = catalog::forge_home();
    let env = AssetEnv {
        scope: Scope::User,
        home_root: &user_root,
        project_root: &home.join("project"),
        now_utc: Utc::now(),
    };
    let installed = match kind {
        CapabilityKind::Skill => forge_agents::install::install_skill(
            agent,
            &env,
            &SkillRef::Builtin { name },
            &mut |_, _| {},
        ),
        CapabilityKind::Expert => forge_agents::install::install_expert(
            agent,
            &env,
            &ExpertRef::Builtin { name },
            &mut |_, _| {},
        ),
    };
    installed.unwrap_or_else(|error| panic!("经生产写径安装 {name}: {error:?}"));
}

fn seed_opencode_external_fixtures() {
    let user_root = catalog::user_root();
    let layout = Agent::OpenCode.definition().install.user;
    let skill_dir = layout.skill_dir.resolve(&user_root).join(OC_SKILL);
    std::fs::create_dir_all(&skill_dir).expect("外部技能目录");
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\ndescription: External OpenCode skill placed by walkthrough.\n---\n",
    )
    .expect("外部 SKILL.md");
    let agents_dir = layout.agents_dir.resolve(&user_root);
    std::fs::create_dir_all(&agents_dir).expect("外部子代理目录");
    std::fs::write(
        agents_dir.join(format!("{OC_EXPERT}.md")),
        "---\ndescription: External OpenCode agent placed by walkthrough.\nmode: subagent\n---\n",
    )
    .expect("外部子代理");
}

fn assert_no_app_builtin(window: &Window, agent: &str) {
    assert!(
        !filter_tab_present(window, 3),
        "{agent} 无应用内置来源，第四筛片不渲染"
    );
    assert!(
        window
            .try_find(ElementId::from("integration-builtin-group-header"))
            .is_none(),
        "{agent} 不渲染内置组头"
    );
}

fn assert_entry_text(window: &Window, expected: &str) {
    assert!(
        texts(window).iter().any(|text| text.text() == expected),
        "应渲染行文本 {expected:?}，实际：{:?}",
        texts(window)
            .iter()
            .map(|text| text.text().to_owned())
            .collect::<Vec<_>>()
    );
}

fn row_cell_text(window: &Window, name: &str, cell: &str) -> String {
    let ix = rendered_row_ix(window, name).unwrap_or_else(|| panic!("行 {name} 应已渲染"));
    let key = ElementId::Name(SharedString::from(format!("integration-row-{ix}-{cell}")));
    texts(window)
        .into_iter()
        .find(|text| text.path().last() == Some(&key))
        .map_or_default(|text| text.text().to_owned())
}

fn assert_user_cell_installed(window: &Window, name: &str) {
    let cell = row_cell_text(window, name, "user-cell");
    assert!(
        cell.starts_with("用户级|") && cell.contains("|已安装|") && cell.contains(name),
        "{name} 用户级格应显示已安装与落点：{cell:?}"
    );
    let ix = rendered_row_ix(window, name).expect("行号");
    assert!(
        window
            .try_find(ElementId::Name(SharedString::from(format!(
                "integration-row-{ix}-user-cell-path"
            ))))
            .is_some_and(|element| element.visible()),
        "{name} 用户级落点路径应在场"
    );
}

fn assert_compiled_builtin_row(window: &Window, name: &str, kind: &str) {
    assert_entry_text(window, &format!("{name}|{kind} · 编译内置"));
    assert_eq!(
        row_cell_text(window, name, "builtin-cell"),
        "OpenCode内置|随应用|编译内置",
        "编译内置{name}行路径位显示编译内置"
    );
    let ix = rendered_row_ix(window, name).unwrap_or_else(|| panic!("行 {name} 应已渲染"));
    assert!(
        window
            .try_find(ElementId::Name(SharedString::from(format!("goto-{ix}"))))
            .is_none()
            && window
                .try_find(ElementId::Name(SharedString::from(format!("adopt-{ix}"))))
                .is_none(),
        "编译内置{name}行快捷位为空，无跳转与纳管动作"
    );
}

fn assert_opencode_app_builtin(window: &Window) {
    assert_eq!(
        filter_tab_text(window, 3).as_deref(),
        Some("OpenCode内置"),
        "第四筛片标签随应用显示名"
    );
    assert!(
        filter_tab_present(window, 3),
        "有内置来源的应用应显示第四筛片"
    );
    assert_eq!(
        observed(window, "integration-builtin-group-header").as_deref(),
        Some("OpenCode内置 · 取证 2.7.0 · 2027-01-01"),
        "内置组头带静态表取证版本与日期"
    );
    assert!(
        observed(window, "integration-builtin-warning").is_none(),
        "纯静态表探查不得产生警告行"
    );
    for skill in ["opencode", "report"] {
        assert_compiled_builtin_row(window, skill, "技能");
    }
    for agent in ["build", "explore", "general", "plan"] {
        assert_compiled_builtin_row(window, agent, "子代理");
    }
}

fn pi_scenario() -> Scenario {
    scenario(
        "integration-pi-rows",
        vec![
            clear_agent_dirs(),
            Step::Act {
                describe: "经生产写径把 Forge 技能与专家装到 Pi 用户级",
                action: Box::new(|_, _, _| {
                    for skill in PI_SKILLS {
                        install_user_builtin(Agent::Pi, CapabilityKind::Skill, skill);
                    }
                    for expert in PI_EXPERTS {
                        install_user_builtin(Agent::Pi, CapabilityKind::Expert, expert);
                    }
                }),
            },
        ]
        .into_iter()
        .chain(pick_agent("Pi"))
        .chain([
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_no_app_builtin(window, "Pi");
                for skill in PI_SKILLS {
                    assert_entry_text(window, &format!("{skill}|技能 · Forge 内置"));
                    assert_user_cell_installed(window, skill);
                }
            })),
            Step::Scroll {
                control: "滚动集成表到专家区",
                at: Anchor::At(point(px(600.), px(500.))),
                delta: point(px(0.), px(-1008.)),
            },
            settle_when("Forge 专家行 ui-craftsman 与 forge-worker 滚入视口", |_, window, _| {
                let rendered = rendered_entry_names(window);
                PI_EXPERTS
                    .iter()
                    .all(|name| rendered.iter().any(|rendered| rendered == name))
            }),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_no_app_builtin(window, "Pi");
                for expert in PI_EXPERTS {
                    assert_entry_text(window, &format!("{expert}|专家 · Forge 内置"));
                    assert_user_cell_installed(window, expert);
                }
                assert!(
                    texts(window).iter().all(|text| !text.text().contains("应用内置")),
                    "Pi 无应用内置行"
                );
            })),
            Step::Snapshot("integration-pi-rows"),
            clear_agent_dirs(),
        ])
        .collect(),
    )
}

fn opencode_scenario() -> Scenario {
    scenario(
        "integration-opencode-rows",
        vec![
            clear_agent_dirs(),
            Step::Act {
                describe: "预置 OpenCode 用户级外部技能与子代理夹具（落点按 opencode layout 解析）",
                action: Box::new(|_, _, _| seed_opencode_external_fixtures()),
            },
        ]
        .into_iter()
        .chain(pick_agent("OpenCode"))
        .chain([
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_entry_text(
                    window,
                    &format!("{OC_FORGE_SKILL}|技能 · Forge 内置"),
                );
            })),
            Step::Scroll {
                control: "滚动集成表到表尾",
                at: Anchor::At(point(px(600.), px(500.))),
                delta: point(px(0.), px(-3000.)),
            },
            settle_when("外部行与静态表内置行滚入视口", |_, window, _| {
                let rendered = rendered_entry_names(window);
                [OC_SKILL, OC_EXPERT, "opencode", "plan"]
                    .iter()
                    .all(|name| rendered.iter().any(|rendered| rendered == name))
            }),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_entry_text(window, &format!("{OC_SKILL}|技能 · 外部"));
                assert_entry_text(window, &format!("{OC_EXPERT}|专家 · 外部"));
                assert_user_cell_installed(window, OC_SKILL);
                assert_user_cell_installed(window, OC_EXPERT);
                assert_opencode_app_builtin(window);
            })),
            Step::Snapshot("integration-opencode-rows"),
            click(
                "切到第四筛片",
                Anchor::Segment {
                    bar: FILTER_BAR,
                    index: 3,
                },
            ),
            settle_when("第四筛片下只剩静态表内置行", |_, window, _| {
                let rendered = rendered_entry_names(window);
                rendered.len() == OC_BUILTIN_ROWS.len()
                    && rendered
                        .iter()
                        .zip(OC_BUILTIN_ROWS)
                        .all(|(rendered, expected)| rendered == expected)
            }),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_opencode_app_builtin(window);
                assert!(
                    texts(window).iter().all(|text| !text.text().contains("外部")),
                    "内置筛片下不渲染外部行"
                );
            })),
            clear_agent_dirs(),
        ])
        .collect(),
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    scenarios_on(
        PageId::Integration,
        vec![pi_scenario(), opencode_scenario()],
    )
}
