//! 删除自定义条目级联对话框走查（ui-usage §6，test-strategy §2 Goal 8 的 ui
//! 条）：分组计数断 delete_scan/delete_failures 真实状态，版式以截图目视；
//! 级联落盘由集成测试断言。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::Utc;
use forge_agents::install::AssetEnv;
use forge_agents::{AGENTS, CapabilityKind, Scope};
use forge_compose::open_forge_db;
use forge_ui::catalog;
use forge_ui::experts_page::ExpertsPage;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillsPage;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, ElementId, SharedString, Window};

use super::support::{
    click, click_sidebar, experts_state, reload_studio, scenario, settle_dialog_stable,
    skills_state,
};
use crate::harness::{Anchor, Scenario, Step, settle_when};

const SKILL: &str = "cascade-skill";
const EXPERT: &str = "cascade-expert";
const FAIL_SKILL: &str = "cascade-skill-fail";
const PROJ_A_ID: &str = "cascade-proj-a";
const PROJ_A_KEY: &str = "cascade-proj-a";
const PROJ_A_TITLE: &str = "级联走查项目甲";
const PROJ_BROKEN_ID: &str = "cascade-proj-broken";
const PROJ_BROKEN_KEY: &str = "cascade-proj-broken";
const PROJ_BROKEN_TITLE: &str = "级联扫描失败项目";

/// 期望组表：组头 / 项目键（用户级为空）/ 计数（None = 按生产读面逐 Agent 推导）。
const SKILL_GROUPS: &[(&str, &str, Option<usize>)] = &[
    ("用户级", "", None),
    (PROJ_A_TITLE, PROJ_A_KEY, None),
];
/// 扫描失败的项目产出空组（组头在场、0 条），失败原因作灰字行挂组内。
const SCAN_FAIL_GROUPS: &[(&str, &str, Option<usize>)] = &[
    ("用户级", "", None),
    (PROJ_A_TITLE, PROJ_A_KEY, None),
    (PROJ_BROKEN_TITLE, PROJ_BROKEN_KEY, Some(0)),
];

/// 扫描应列的落点条数：逐 Agent 经生产读面 `capabilities::status` 推导（共享
/// 落点目录的后装 Agent 读面判 Missing；扫描正确性由 2.4 集成测试覆盖）。
fn landed_target_count(kind: CapabilityKind, scope: Scope, root: &Path, name: &str) -> usize {
    let home = forge_home();
    (0..AGENTS.len())
        .filter(|agent_ix| {
            forge_agents::capabilities::status(
                &home,
                kind,
                name,
                AGENTS[*agent_ix],
                scope,
                root,
                true,
            )
            .status
                != forge_agents::capabilities::EntryStatus::Missing
        })
        .count()
}

fn delete_cancel_anchor(kind: CapabilityKind) -> &'static str {
    match kind {
        CapabilityKind::Skill => "skill-delete-cancel",
        CapabilityKind::Expert => "expert-delete-cancel",
    }
}

struct CascadeClock;

impl forge_infra::ports::Clock for CascadeClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

fn forge_home() -> PathBuf {
    catalog::forge_home()
}

fn project_a_root() -> PathBuf {
    forge_home().join("cascade-project-a")
}

/// 项目登记无测试侧 service 写径：forge_dir 随项目根，避免 INSERT OR IGNORE
/// 撞唯一约束；主工作区行给出扫描所用的项目根。
fn seed_cascade_project(id: &str, key: &str, title: &str, ws_root: &Path) {
    let home = forge_home();
    crate::project_seed::seed_project_row_at(
        &home,
        id,
        key,
        title,
        &ws_root.join(".forge"),
    );
    open_forge_db(&home, &CascadeClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [
                id,
                format!("{id}-ws-main").as_str(),
                ws_root.to_string_lossy().as_ref(),
            ],
        )
        .expect("预置级联夹具项目主工作区行");
}

fn canonical_exists(kind: CapabilityKind, name: &str) -> bool {
    forge_agents::capabilities::list(&forge_home())
        .expect("列能力正本")
        .entries
        .iter()
        .any(|entry| entry.kind == kind && entry.name == name)
}

/// 自定义技能正本（幂等：已存在即跳过，多场景共享同一次运行的临时根）。
fn seed_custom_skill(name: &str) {
    if canonical_exists(CapabilityKind::Skill, name) {
        return;
    }
    let home = forge_home();
    forge_agents::capabilities::create_skill(&home, name).expect("创建技能正本");
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("SKILL.md"),
        format!("---\nname: {name}\ndescription: 级联走查技能\n---\n\n正文").into_bytes(),
    );
    forge_agents::capabilities::save_skill(&home, name, &files).expect("保存技能正本");
    for agent in AGENTS {
        forge_agents::capabilities::record_rendered(&home, CapabilityKind::Skill, name, agent)
            .expect("登记技能渲染记录");
    }
}

/// 自定义专家正本（幂等同上）。
fn seed_custom_expert(name: &str) {
    if canonical_exists(CapabilityKind::Expert, name) {
        return;
    }
    let home = forge_home();
    forge_agents::capabilities::create_expert(&home, name).expect("创建专家正本");
    let source = format!(
        "---\nname: {name}\ndescription: 级联走查专家\n---\n\n正文\n{}",
        forge_agents::MARKER
    );
    forge_agents::capabilities::save_expert(&home, name, &source).expect("保存专家正本");
    for agent in AGENTS {
        forge_agents::capabilities::record_rendered(&home, CapabilityKind::Expert, name, agent)
            .expect("登记专家渲染记录");
    }
}

/// 经生产写径把自定义条目装到指定层级（逐 Agent）。
fn install_custom_at(kind: CapabilityKind, scope: Scope, root: &Path, name: &str) {
    let env = AssetEnv {
        scope,
        home_root: root,
        project_root: root,
        now_utc: Utc::now(),
    };
    let home = forge_home();
    let mut emit = |_: bool, _: &str| {};
    for agent in AGENTS {
        let result = match kind {
            CapabilityKind::Skill => forge_agents::capabilities::install_custom_skill(
                &home, agent, &env, name, &mut emit,
            ),
            CapabilityKind::Expert => forge_agents::capabilities::install_custom_expert(
                &home, agent, &env, name, &mut emit,
            ),
        };
        result.expect("经生产写径安装自定义条目");
    }
}

fn seed_project_a() {
    std::fs::create_dir_all(project_a_root()).expect("创建项目甲根目录");
    seed_cascade_project(PROJ_A_ID, PROJ_A_KEY, PROJ_A_TITLE, &project_a_root());
}

fn select_entry(kind: CapabilityKind, name: &'static str) -> Step {
    let page_id = match kind {
        CapabilityKind::Skill => PageId::Skills,
        CapabilityKind::Expert => PageId::Experts,
    };
    Step::Act {
        describe: "选择自定义条目",
        action: Box::new(move |studio, _, cx| {
            let view = studio
                .read(cx)
                .page_view(page_id)
                .unwrap_or_else(|| panic!("页面 {page_id:?} 尚未创建"));
            match kind {
                CapabilityKind::Skill => view
                    .downcast::<SkillsPage>()
                    .expect("技能页视图类型不符")
                    .update(cx, |page, cx| page.select(name, cx)),
                CapabilityKind::Expert => view
                    .downcast::<ExpertsPage>()
                    .expect("专家页视图类型不符")
                    .update(cx, |page, cx| page.select(name, cx)),
            }
        }),
    }
}

fn visible(window: &Window, name: &str) -> bool {
    window
        .try_find(ElementId::Name(SharedString::from(name.to_owned())))
        .is_some_and(|element| element.visible())
}

fn settle_anchor_visible(describe: &'static str, anchor: String) -> Step {
    settle_when(describe, move |_, window, _| visible(window, &anchor))
}

fn scan_of(kind: CapabilityKind, studio: &Studio, cx: &App) -> Option<catalog::DeleteScan> {
    match kind {
        CapabilityKind::Skill => skills_state(studio, cx).delete_scan.clone(),
        CapabilityKind::Expert => experts_state(studio, cx).delete_scan.clone(),
    }
}

/// 壳清单还含其他场景装配期播种的项目（表现为空组）：期望组外容忍空组。
fn expect_scan_groups(
    kind: CapabilityKind,
    name: &'static str,
    expected: &'static [(&'static str, &'static str, Option<usize>)],
    expected_failures: &'static [&'static str],
) -> Step {
    Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let scan = scan_of(kind, studio, cx)
            .unwrap_or_else(|| panic!("删除对话框级联扫描结果应在场"));
        let user_root = catalog::user_root();
        let mut cursor = 0usize;
        for (label, key, forced) in expected {
            let index = scan.groups[cursor..]
                .iter()
                .position(|group| group.label == *label)
                .unwrap_or_else(|| panic!("期望组「{label}」应按序在场，实际 {:?}", scan.groups))
                + cursor;
            cursor = index + 1;
            let group = &scan.groups[index];
            let count = forced.unwrap_or_else(|| {
                if key.is_empty() {
                    landed_target_count(kind, Scope::User, &user_root, name)
                } else {
                    landed_target_count(kind, Scope::Project, &project_a_root(), name)
                }
            });
            assert_eq!(
                group.targets.len(),
                count,
                "组「{label}」应列 {count} 条落点"
            );
            for target in &group.targets {
                assert!(target.agent_ix < AGENTS.len(), "落点 Agent 序号应在册");
                if key.is_empty() {
                    assert_eq!(
                        target.scope,
                        Scope::User,
                        "组「{label}」的落点应为用户级"
                    );
                    assert!(
                        target.project.is_none(),
                        "组「{label}」的落点不应挂项目"
                    );
                } else {
                    assert_eq!(
                        target.scope,
                        Scope::Project,
                        "组「{label}」的落点应为项目级"
                    );
                    let project = target
                        .project
                        .as_ref()
                        .unwrap_or_else(|| panic!("组「{label}」的落点应挂项目"));
                    assert_eq!(project.key, *key, "组「{label}」的落点项目应为 {key}");
                }
            }
        }
        for group in &scan.groups[cursor..] {
            assert!(
                group.targets.is_empty(),
                "期望组之外的组「{}」不应有落点，实际 {:?}",
                group.label,
                group.targets
            );
        }
        if expected_failures.is_empty() {
            assert!(
                scan.failures.is_empty(),
                "不应有扫描失败，实际 {:?}",
                scan.failures
            );
        } else {
            for label in expected_failures {
                let failure = scan
                    .failures
                    .iter()
                    .find(|failure| failure.project.as_deref() == Some(*label))
                    .unwrap_or_else(|| {
                        panic!("应记录项目「{label}」的扫描失败，实际 {:?}", scan.failures)
                    });
                assert_ne!(failure.reason, "", "扫描失败应带原因文案");
            }
        }
    }))
}

/// 打开删除对话框：选条目 → 点删除锚 → 入场稳态先行 →
/// 级联扫描收敛（delete_scan 在场）。
fn open_delete_dialog(kind: CapabilityKind, name: &'static str) -> Vec<Step> {
    let prefix = match kind {
        CapabilityKind::Skill => "skill",
        CapabilityKind::Expert => "expert",
    };
    let delete_anchor = format!("{prefix}-delete-{name}");
    let cancel_anchor = delete_cancel_anchor(kind);
    vec![
        settle_anchor_visible("条目详情头收敛（删除锚在场）", delete_anchor.clone()),
        click(
            "删除自定义条目",
            Anchor::By(ElementId::Name(SharedString::from(delete_anchor))),
        ),
        settle_dialog_stable("删除对话框入场稳态收敛", cancel_anchor),
        settle_when("级联扫描收敛（delete_scan 在场）", move |studio, _, cx| {
            scan_of(kind, studio, cx).is_some()
        }),
    ]
}

fn close_delete_dialog(kind: CapabilityKind) -> Vec<Step> {
    let prefix = match kind {
        CapabilityKind::Skill => "skill",
        CapabilityKind::Expert => "expert",
    };
    // 取消待定态清空的产品缺口待修（取消只关框不清 delete_pick）：只断视觉关闭。
    let gone_anchor = format!("{prefix}-delete-cancel");
    let cancel_anchor = gone_anchor.clone();
    vec![
        // DeleteFailed 后对话框带失败清单重开，退场旧实例短暂并存：
        // Anchor::By 会歧义 panic，取最后一个实例点击（settle_dialog_stable 同口径）。
        Step::Act {
            describe: "点击删除对话框取消（取最后实例）",
            action: Box::new(move |_, window, cx| {
                let bounds = crate::scenarios::support::find_last(window, &cancel_anchor)
                    .unwrap_or_else(|| panic!("删除对话框取消按钮应在场"));
                crate::harness::click(window, &Anchor::At(bounds.center()), cx);
            }),
        },
        settle_when(
            "删除对话框已视觉关闭",
            move |_, window, _| {
                !window
                    .find_all(ElementId::Name(SharedString::from(gone_anchor.clone())))
                    .iter()
                    .any(gpui_kit::test::ElementSnapshot::visible)
            },
        ),
    ]
}

fn settle_projects_loaded_with(key: &'static str) -> Vec<Step> {
    vec![
        reload_studio(),
        settle_when("项目清单收敛（含级联夹具项目）", move |studio, _, _| {
            studio.projects().iter().any(|row| row.key == key)
        }),
    ]
}

/// 删自定义技能：分组落点与各组计数断 delete_scan 真实状态，版式截图目视。
fn skill_groups_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置级联夹具：自定义技能正本 + 项目甲行，生产写径装两级",
        action: Box::new(|_, _, _| {
            seed_custom_skill(SKILL);
            seed_project_a();
            install_custom_at(CapabilityKind::Skill, Scope::User, &catalog::user_root(), SKILL);
            install_custom_at(
                CapabilityKind::Skill,
                Scope::Project,
                &project_a_root(),
                SKILL,
            );
        }),
    }];
    steps.extend(settle_projects_loaded_with(PROJ_A_KEY));
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend(vec![
        select_entry(CapabilityKind::Skill, SKILL),
        Step::Snapshot("cascade-skill-selected"),
    ]);
    steps.extend(open_delete_dialog(CapabilityKind::Skill, SKILL));
    steps.push(expect_scan_groups(
        CapabilityKind::Skill,
        SKILL,
        SKILL_GROUPS,
        &[],
    ));
    steps.push(Step::ExpectState(Box::new(
        |_: &Studio, window: &Window, _: &App| {
            assert!(
                visible(window, "skill-delete-confirm"),
                "删除对话框 danger 确认按钮应在场"
            );
            assert!(
                visible(window, "skill-delete-cancel"),
                "删除对话框取消按钮应在场"
            );
        },
    )));
    steps.push(Step::Snapshot("cascade-skill-groups"));
    steps.extend(close_delete_dialog(CapabilityKind::Skill));
    scenario("cascade-skill-delete-groups", steps)
}

/// 删自定义专家：同构分组断言。
fn expert_groups_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置级联夹具：自定义专家正本 + 项目甲行，生产写径装两级",
        action: Box::new(|_, _, _| {
            seed_custom_expert(EXPERT);
            seed_project_a();
            install_custom_at(
                CapabilityKind::Expert,
                Scope::User,
                &catalog::user_root(),
                EXPERT,
            );
            install_custom_at(
                CapabilityKind::Expert,
                Scope::Project,
                &project_a_root(),
                EXPERT,
            );
        }),
    }];
    steps.extend(settle_projects_loaded_with(PROJ_A_KEY));
    steps.extend(click_sidebar(PageId::Experts));
    steps.extend(vec![
        select_entry(CapabilityKind::Expert, EXPERT),
        Step::Snapshot("cascade-expert-selected"),
    ]);
    steps.extend(open_delete_dialog(CapabilityKind::Expert, EXPERT));
    steps.push(expect_scan_groups(
        CapabilityKind::Expert,
        EXPERT,
        SKILL_GROUPS,
        &[],
    ));
    steps.push(Step::Snapshot("cascade-expert-groups"));
    steps.extend(close_delete_dialog(CapabilityKind::Expert));
    scenario("cascade-expert-delete-groups", steps)
}

/// 扫描失败不阻塞其余项目：失败形态对齐集成测试——专家落点 .md 位换成目录，
/// fs::read 对目录报非 NotFound 错 → 读面 Unknown 带因。
fn scan_failure_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置扫描失败夹具：专家装项目甲 + 断链项目落点 .md 位换目录",
        action: Box::new(|_, _, _| {
            seed_custom_expert(EXPERT);
            seed_project_a();
            install_custom_at(
                CapabilityKind::Expert,
                Scope::Project,
                &project_a_root(),
                EXPERT,
            );
            let broken_root = forge_home().join("cascade-project-broken");
            std::fs::create_dir_all(&broken_root).expect("创建断链项目根目录");
            seed_cascade_project(
                PROJ_BROKEN_ID,
                PROJ_BROKEN_KEY,
                PROJ_BROKEN_TITLE,
                &broken_root,
            );
            let agents =
                forge_agents::agents_dir(AGENTS[0].definition(), Scope::Project, &broken_root);
            let landing = forge_agents::expert_file(AGENTS[0].definition(), &agents, EXPERT);
            std::fs::create_dir_all(&landing).expect("落点 .md 位换成目录");
        }),
    }];
    steps.extend(settle_projects_loaded_with(PROJ_BROKEN_KEY));
    steps.extend(click_sidebar(PageId::Experts));
    steps.push(select_entry(CapabilityKind::Expert, EXPERT));
    steps.extend(open_delete_dialog(CapabilityKind::Expert, EXPERT));
    steps.push(expect_scan_groups(
        CapabilityKind::Expert,
        EXPERT,
        SCAN_FAIL_GROUPS,
        &[PROJ_BROKEN_TITLE],
    ));
    steps.push(settle_when(
        "扫描失败组收敛（失败灰字原因行在场且可读）",
        move |studio, window, cx| {
            let Some(scan) = scan_of(CapabilityKind::Expert, studio, cx) else {
                return false;
            };
            scan.groups
                .iter()
                .any(|group| group.label == PROJ_BROKEN_TITLE && group.targets.is_empty())
                && scan
                    .failures
                    .iter()
                    .filter(|failure| failure.project.as_deref() == Some(PROJ_BROKEN_TITLE))
                    .all(|failure| visible(window, &failure.reason))
        },
    ));
    steps.push(Step::Snapshot("cascade-scan-failure"));
    steps.extend(close_delete_dialog(CapabilityKind::Expert));
    scenario("cascade-delete-scan-failure", steps)
}

/// 卸载失败：确认后对话框不关闭、失败行带琥珀标记。破坏须在开框扫描之后、
/// 确认之前——对话框打开时会重扫，先破坏会被判 Missing 绕开卸载路径。
/// 开框后破坏项目甲落点：目录换成文件占位（remove_dir_all 对文件失败）。
fn corrupt_project_landings_step() -> Step {
    Step::Act {
        describe: "开框后破坏项目甲落点：目录换成文件占位（remove_dir_all 对文件失败）",
        action: Box::new(|studio, _, cx| {
            // 破坏数对齐对话框扫描到的项目落点数（同源复核，防夹具与扫描脱节）。
            let scan = skills_state(studio.read(cx), cx)
                .delete_scan
                .clone()
                .expect("删除对话框级联扫描结果应在场");
            let expected = scan
                .groups
                .iter()
                .find(|group| group.label == PROJ_A_TITLE)
                .map_or(0, |group| group.targets.len());
            let landings: std::collections::BTreeSet<PathBuf> = (0..AGENTS.len())
                .map(|agent_ix| {
                    catalog::install_target_path(
                        CapabilityKind::Skill,
                        agent_ix,
                        Scope::Project,
                        &project_a_root(),
                    )
                    .join(FAIL_SKILL)
                })
                .collect();
            assert!(
                !landings.is_empty() && expected > 0,
                "夹具应至少破坏一个项目落点目录"
            );
            for landing in &landings {
                std::fs::remove_dir_all(landing).expect("移除原落点目录");
                std::fs::write(landing, "占位").expect("写入落点占位文件");
            }
        }),
    }
}

/// 卸载失败反馈：失败数=项目落点数、对话框不关闭、失败行带琥珀标记。
fn expect_uninstall_failure_feedback() -> Vec<Step> {
    vec![
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            let state = skills_state(studio, cx);
            let scan = state
                .delete_scan
                .as_ref()
                .expect("卸载失败核对时 delete_scan 应仍在场");
            let project_targets = scan
                .groups
                .iter()
                .find(|group| group.label == PROJ_A_TITLE)
                .map_or(0, |group| group.targets.len());
            assert_eq!(
                state.delete_failures.len(),
                project_targets,
                "每个项目落点都应卸载失败，实际 failures={:?} scan={:?}",
                state.delete_failures,
                scan
            );
        })),
        Step::ExpectState(Box::new(
            |studio: &Studio, window: &Window, cx: &App| {
                let state = skills_state(studio, cx);
                assert_eq!(
                    state.delete_pick.as_deref(),
                    Some(FAIL_SKILL),
                    "存在卸载失败时删除对话框不应关闭"
                );
                // DeleteFailed 后对话框带失败清单重开，新旧实例短暂并存：
                // 元素在场均用 find_all 任一可见判定，不取单实例（避免歧义 panic）。
                let cancel_present = window
                    .find_all(ElementId::from("skill-delete-cancel"))
                    .iter()
                    .any(gpui_kit::test::ElementSnapshot::visible);
                assert!(cancel_present, "卸载失败后对话框仍应可关闭");
                for failure in &state.delete_failures {
                    assert!(
                        failure
                            .target
                            .project
                            .as_ref()
                            .is_some_and(|project| project.key == PROJ_A_KEY),
                        "失败落点应全部落在项目甲：{failure:?}"
                    );
                    let marker_present = window
                        .find_all(ElementId::from("tag-卸载失败"))
                        .iter()
                        .any(gpui_kit::test::ElementSnapshot::visible);
                    assert!(marker_present, "失败落点行应带独立琥珀「卸载失败」标记");
                    assert!(
                        visible(window, &failure.reason),
                        "失败原因应在行内可见（最内层、不嵌套）：{}",
                        failure.reason
                    );
                }
            },
        )),
    ]
}

fn uninstall_failure_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置卸载失败夹具：技能两级已装（先不破坏落点）",
        action: Box::new(|_, _, _| {
            seed_custom_skill(FAIL_SKILL);
            seed_project_a();
            install_custom_at(
                CapabilityKind::Skill,
                Scope::User,
                &catalog::user_root(),
                FAIL_SKILL,
            );
            install_custom_at(
                CapabilityKind::Skill,
                Scope::Project,
                &project_a_root(),
                FAIL_SKILL,
            );
        }),
    }];
    steps.extend(settle_projects_loaded_with(PROJ_A_KEY));
    steps.extend(click_sidebar(PageId::Skills));
    steps.push(select_entry(CapabilityKind::Skill, FAIL_SKILL));
    steps.extend(open_delete_dialog(CapabilityKind::Skill, FAIL_SKILL));
    steps.push(corrupt_project_landings_step());
    steps.push(click(
        "确认删除并卸载",
        Anchor::By(ElementId::Name(SharedString::from("skill-delete-confirm"))),
    ));
    steps.push(settle_when("级联卸载回流（busy 收敛）", |studio, _, cx| {
        !skills_state(studio, cx).busy
    }));
    steps.extend(expect_uninstall_failure_feedback());
    // 止于失败态快照：对话框不关闭正是本场景的 AC，失败后取消收尾受
    // DeleteFailed 重开的双实例影响，不做非验收内的清理交互。
    steps.push(Step::Snapshot("cascade-uninstall-failure"));
    scenario("cascade-delete-uninstall-failure", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        skill_groups_scenario(),
        expert_groups_scenario(),
        scan_failure_scenario(),
        uninstall_failure_scenario(),
    ]
}
