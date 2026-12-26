//! 删除自定义条目级联的进程内集成测试：临时 home + 两个伪造项目，
//! 夹具只经生产写径预置（capabilities::create_skill/save_skill + AssetEnv
//! 逐 Agent 安装），扫描与编排直调 forge_ui::catalog，落盘状态断言。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use forge_agents::{AGENTS, CapabilityKind, Scope, agents_dir, expert_file};
use tempfile::TempDir;

use forge_ui::catalog;
use forge_ui::catalog::{DeleteScan, ProjectRef, delete_cascade, scan_delete_targets};
use forge_ui::project_list::ProjectRow;

const SKILL: &str = "my-skill";
const EXPERT: &str = "my-expert";

fn skill_files(name: &str) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("SKILL.md"),
        format!("---\nname: {name}\ndescription: 级联测试\n---\n\n正文").into_bytes(),
    );
    files
}

fn seed_custom_skill(forge_home: &Path, name: &str) {
    forge_agents::capabilities::create_skill(forge_home, name).expect("create skill");
    forge_agents::capabilities::save_skill(forge_home, name, &skill_files(name))
        .expect("save skill");
    for agent in AGENTS {
        forge_agents::capabilities::record_rendered(
            forge_home,
            CapabilityKind::Skill,
            name,
            agent,
            Scope::User,
            forge_home,
        )
        .expect("record rendered");
    }
}

fn seed_custom_expert(forge_home: &Path, name: &str) {
    forge_agents::capabilities::create_expert(forge_home, name).expect("create expert");
    let source = format!(
        "---\nname: {name}\ndescription: 级联测试\n---\n\n正文\n{}",
        forge_agents::MARKER
    );
    forge_agents::capabilities::save_expert(forge_home, name, &source).expect("save expert");
    for agent in AGENTS {
        forge_agents::capabilities::record_rendered(
            forge_home,
            CapabilityKind::Expert,
            name,
            agent,
            Scope::User,
            forge_home,
        )
        .expect("record rendered");
    }
}

fn install_at(forge_home: &Path, kind: CapabilityKind, scope: Scope, root: &Path, name: &str) {
    let env = forge_agents::install::AssetEnv {
        scope,
        home_root: root,
        project_root: root,
        now_utc: chrono::Utc::now(),
    };
    let mut emit = |_: bool, _: &str| {};
    for agent in AGENTS {
        let result = match kind {
            CapabilityKind::Skill => forge_agents::capabilities::install_custom_skill(
                forge_home, agent, &env, name, &mut emit,
            ),
            CapabilityKind::Expert => forge_agents::capabilities::install_custom_expert(
                forge_home, agent, &env, name, &mut emit,
            ),
        };
        result.expect("install custom entry");
    }
}

struct Rig {
    home: TempDir,
    project_a: TempDir,
    project_b: TempDir,
}

impl Rig {
    fn new() -> Self {
        Self {
            home: TempDir::new().expect("临时 home"),
            project_a: TempDir::new().expect("项目 A"),
            project_b: TempDir::new().expect("项目 B"),
        }
    }

    fn forge_home(&self) -> &Path {
        self.home.path()
    }

    fn projects(&self) -> Vec<ProjectRow> {
        vec![
            ProjectRow {
                key: "proj-a".to_string(),
                title: "项目甲".to_string(),
                path: self.project_a.path().to_string_lossy().to_string(),
                ..ProjectRow::default()
            },
            ProjectRow {
                key: "proj-b".to_string(),
                title: "项目乙".to_string(),
                path: self.project_b.path().to_string_lossy().to_string(),
                ..ProjectRow::default()
            },
        ]
    }
}

fn landing_path(
    kind: CapabilityKind,
    agent_ix: usize,
    scope: Scope,
    root: &Path,
    name: &str,
) -> PathBuf {
    let agent = AGENTS[agent_ix];
    let definition = agent.definition();
    match kind {
        CapabilityKind::Skill => {
            catalog::install_target_path(kind, agent_ix, scope, root).join(name)
        }
        CapabilityKind::Expert => {
            let agents = agents_dir(definition, scope, root);
            expert_file(definition, &agents, name)
        }
    }
}

fn all_landing_paths(kind: CapabilityKind, roots: &[(Scope, &Path)], name: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (scope, root) in roots {
        for agent_ix in 0..AGENTS.len() {
            paths.push(landing_path(kind, agent_ix, *scope, root, name));
        }
    }
    paths
}

fn assert_all_landing_paths_gone(kind: CapabilityKind, roots: &[(Scope, &Path)], name: &str) {
    for path in all_landing_paths(kind, roots, name) {
        let err = fs::symlink_metadata(&path).expect_err("落点应已移除，实际仍存在");
        assert_eq!(
            err.kind(),
            std::io::ErrorKind::NotFound,
            "落点应已移除：{}",
            path.display()
        );
    }
}

fn canonical_exists(forge_home: &Path, kind: CapabilityKind, name: &str) -> bool {
    forge_agents::capabilities::list(forge_home)
        .expect("list capabilities")
        .entries
        .iter()
        .any(|entry| entry.kind == kind && entry.name == name)
}

fn group_labels(scan: &DeleteScan) -> Vec<&str> {
    scan.groups
        .iter()
        .map(|group| group.label.as_str())
        .collect()
}

fn group_target_count(scan: &DeleteScan, label: &str) -> usize {
    scan.groups
        .iter()
        .find(|group| group.label == label)
        .map_or(0, |group| group.targets.len())
}

fn user_and_projects(rig: &Rig) -> Vec<(Scope, &Path)> {
    vec![
        (Scope::User, rig.home.path()),
        (Scope::Project, rig.project_a.path()),
        (Scope::Project, rig.project_b.path()),
    ]
}

fn user_and_project_a(rig: &Rig) -> Vec<(Scope, &Path)> {
    vec![
        (Scope::User, rig.home.path()),
        (Scope::Project, rig.project_a.path()),
    ]
}

#[test]
fn deleting_custom_skill_removes_user_and_all_project_landings() {
    let rig = Rig::new();
    seed_custom_skill(rig.forge_home(), SKILL);
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::User,
        rig.home.path(),
        SKILL,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::Project,
        rig.project_a.path(),
        SKILL,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::Project,
        rig.project_b.path(),
        SKILL,
    );

    let scan = scan_delete_targets(
        CapabilityKind::Skill,
        SKILL,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    assert_eq!(scan.failures, Vec::new());
    assert_eq!(group_labels(&scan), vec!["用户级", "项目甲", "项目乙"]);
    assert_eq!(group_target_count(&scan, "用户级"), AGENTS.len());
    assert_eq!(group_target_count(&scan, "项目甲"), AGENTS.len());
    assert_eq!(group_target_count(&scan, "项目乙"), AGENTS.len());

    let outcome = delete_cascade(
        rig.forge_home(),
        CapabilityKind::Skill,
        SKILL,
        rig.home.path(),
        &scan,
    );
    assert_eq!(outcome.failures, Vec::new());
    assert_eq!(outcome.canonical_delete_error, None);
    assert!(outcome.canonical_deleted());
    assert_all_landing_paths_gone(CapabilityKind::Skill, &user_and_projects(&rig), SKILL);
    assert!(!canonical_exists(
        rig.forge_home(),
        CapabilityKind::Skill,
        SKILL
    ));
}

#[test]
fn deleting_custom_expert_removes_user_and_all_project_landings() {
    let rig = Rig::new();
    seed_custom_expert(rig.forge_home(), EXPERT);
    install_at(
        rig.forge_home(),
        CapabilityKind::Expert,
        Scope::User,
        rig.home.path(),
        EXPERT,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Expert,
        Scope::Project,
        rig.project_a.path(),
        EXPERT,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Expert,
        Scope::Project,
        rig.project_b.path(),
        EXPERT,
    );

    let scan = scan_delete_targets(
        CapabilityKind::Expert,
        EXPERT,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    assert_eq!(scan.failures, Vec::new());
    assert_eq!(group_labels(&scan), vec!["用户级", "项目甲", "项目乙"]);
    assert_eq!(group_target_count(&scan, "用户级"), AGENTS.len());
    assert_eq!(group_target_count(&scan, "项目甲"), AGENTS.len());

    let outcome = delete_cascade(
        rig.forge_home(),
        CapabilityKind::Expert,
        EXPERT,
        rig.home.path(),
        &scan,
    );
    assert_eq!(outcome.failures, Vec::new());
    assert!(outcome.canonical_deleted());
    assert_all_landing_paths_gone(CapabilityKind::Expert, &user_and_projects(&rig), EXPERT);
    assert!(!canonical_exists(
        rig.forge_home(),
        CapabilityKind::Expert,
        EXPERT
    ));
}

#[test]
fn project_uninstall_failure_keeps_canonical_and_uninstalls_the_rest() {
    let rig = Rig::new();
    seed_custom_skill(rig.forge_home(), SKILL);
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::User,
        rig.home.path(),
        SKILL,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::Project,
        rig.project_a.path(),
        SKILL,
    );
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::Project,
        rig.project_b.path(),
        SKILL,
    );

    let scan = scan_delete_targets(
        CapabilityKind::Skill,
        SKILL,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    assert_eq!(scan.failures, Vec::new());

    // 卸载路径不经 CommandRunner：把项目乙的技能落点目录换成普通文件，
    // remove_dir_all 对文件失败，制造单项卸载失败。多 Agent 可能共享同一
    // 落点目录，去重后每个路径只破坏一次。
    let mut corrupted = Vec::new();
    for agent_ix in 0..AGENTS.len() {
        let target = landing_path(
            CapabilityKind::Skill,
            agent_ix,
            Scope::Project,
            rig.project_b.path(),
            SKILL,
        );
        if corrupted.contains(&target) {
            continue;
        }
        fs::remove_dir_all(&target).expect("移除原目录");
        fs::write(&target, "占位").expect("写入文件占位");
        corrupted.push(target);
    }

    let outcome = delete_cascade(
        rig.forge_home(),
        CapabilityKind::Skill,
        SKILL,
        rig.home.path(),
        &scan,
    );
    assert_eq!(
        outcome.failures.len(),
        AGENTS.len(),
        "项目乙每个 Agent 落点都应卸载失败（共享落点按路径去重破坏）"
    );
    assert!(
        outcome.failures.iter().all(|failure| failure
            .target
            .project
            .as_ref()
            .is_some_and(|project| project.key == "proj-b")),
        "失败项应全部落在项目乙：{:?}",
        outcome.failures
    );
    assert!(
        outcome
            .failures
            .iter()
            .all(|failure| !failure.reason.contains("文件写入失败")
                && !failure.reason.contains("安装写入失败")
                && !failure.reason.is_empty()),
        "失败原因应只留最内层、不重复嵌套：{:?}",
        outcome.failures
    );
    assert!(!outcome.canonical_deleted());
    assert!(canonical_exists(
        rig.forge_home(),
        CapabilityKind::Skill,
        SKILL
    ));
    assert_all_landing_paths_gone(CapabilityKind::Skill, &user_and_project_a(&rig), SKILL);
}

#[test]
fn scan_failure_records_project_and_continues_the_rest() {
    let rig = Rig::new();
    seed_custom_expert(rig.forge_home(), EXPERT);
    install_at(
        rig.forge_home(),
        CapabilityKind::Expert,
        Scope::Project,
        rig.project_a.path(),
        EXPERT,
    );

    // 项目乙落点读失败：落点 .md 位置换成目录，fs::read 对目录报非
    // NotFound 错 → on_disk 摘要读取 Err → Unknown 带因 → 记扫描失败。
    let target = landing_path(
        CapabilityKind::Expert,
        0,
        Scope::Project,
        rig.project_b.path(),
        EXPERT,
    );
    fs::create_dir_all(&target).expect("落点 .md 位置换成目录");

    let scan = scan_delete_targets(
        CapabilityKind::Expert,
        EXPERT,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    let failure_for_b = scan
        .failures
        .iter()
        .find(|failure| failure.project.as_deref() == Some("项目乙"))
        .unwrap_or_else(|| panic!("项目乙应记扫描失败：{:?}", scan.failures));
    assert_ne!(failure_for_b.reason, "");
    assert!(
        group_labels(&scan).contains(&"项目乙"),
        "扫描失败的项目也应产出组（空组带失败说明），实际 {:?}",
        group_labels(&scan)
    );
    assert_eq!(group_target_count(&scan, "项目乙"), 0);
    assert_eq!(group_target_count(&scan, "项目甲"), AGENTS.len());
    assert_eq!(group_target_count(&scan, "用户级"), 0);

    let outcome = delete_cascade(
        rig.forge_home(),
        CapabilityKind::Expert,
        EXPERT,
        rig.home.path(),
        &scan,
    );
    assert_eq!(outcome.failures, Vec::new());
    assert!(outcome.canonical_deleted());
    assert_all_landing_paths_gone(
        CapabilityKind::Expert,
        &[(Scope::Project, rig.project_a.path())],
        EXPERT,
    );
}

#[test]
fn scan_without_any_landing_yields_three_empty_groups() {
    let rig = Rig::new();
    seed_custom_skill(rig.forge_home(), SKILL);

    let scan = scan_delete_targets(
        CapabilityKind::Skill,
        SKILL,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    assert_eq!(scan.failures, Vec::new());
    assert_eq!(group_labels(&scan), vec!["用户级", "项目甲", "项目乙"]);
    assert_eq!(group_target_count(&scan, "用户级"), 0);
    assert_eq!(group_target_count(&scan, "项目甲"), 0);
    assert_eq!(group_target_count(&scan, "项目乙"), 0);
}

#[test]
fn project_ref_keeps_key_name_and_root_from_project_row() {
    let rig = Rig::new();
    seed_custom_skill(rig.forge_home(), SKILL);
    install_at(
        rig.forge_home(),
        CapabilityKind::Skill,
        Scope::Project,
        rig.project_a.path(),
        SKILL,
    );

    let scan = scan_delete_targets(
        CapabilityKind::Skill,
        SKILL,
        rig.forge_home(),
        rig.home.path(),
        &rig.projects(),
    );
    let target = &scan.groups[1].targets[0];
    assert_eq!(
        target.project,
        Some(ProjectRef {
            key: "proj-a".to_string(),
            name: "项目甲".to_string(),
            root: rig.project_a.path().to_path_buf(),
        })
    );
    assert_eq!(target.scope, Scope::Project);
}
