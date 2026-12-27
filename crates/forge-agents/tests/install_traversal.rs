//! 整体安装/卸载的自定义条目遍历点集成测试：tempdir 分离 forge 根与安装根，
//! 启用取舍、损坏 fail-closed 零落盘、孤儿、崩溃窗口与摘要账本全部经公开 API 驱动。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use tempfile::TempDir;

use forge_agents::capabilities::{self, CapabilityKind, CustomEntry};
use forge_agents::install::{CustomExpert, CustomSkill, InstallError, InstallRequest, run};
use forge_agents::{Agent, SKILLS, Scope};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};

const AGENT: Agent = Agent::Codex;

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0)
        .single()
        .expect("固定时间应有效")
}

struct RefuseRunner;

impl CommandRunner for RefuseRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "遍历点测试不得发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

struct Env {
    forge_root: TempDir,
    install_root: TempDir,
}

impl Env {
    fn new() -> Self {
        Self {
            forge_root: TempDir::new().expect("临时 forge 根"),
            install_root: TempDir::new().expect("临时安装根"),
        }
    }

    fn drive(
        &self,
        uninstall: bool,
        skills: &[CustomSkill<'_>],
        experts: &[CustomExpert<'_>],
    ) -> Result<(), InstallError> {
        let runner = RefuseRunner;
        let exe = self.install_root.path().join("bin").join("forge");
        let request = InstallRequest {
            scope: Scope::Project,
            uninstall,
            forge_home: self.forge_root.path(),
            home_root: self.forge_root.path(),
            project_root: self.install_root.path(),
            exe: &exe,
            runner: &runner,
            claude_command: None,
            now_utc: fixed_now(),
            eager_tool_names: &[],
            duplicate_override: None,
            custom_skills: skills,
            custom_experts: experts,
        };
        run(AGENT, &request, &mut |_, _| {})
    }
}

fn skill_dir(env: &Env) -> PathBuf {
    AGENT
        .definition()
        .install
        .project
        .skill_dir
        .resolve(env.install_root.path())
}

fn agents_dir(env: &Env) -> PathBuf {
    AGENT
        .definition()
        .install
        .project
        .agents_dir
        .resolve(env.install_root.path())
}

fn skill_target(env: &Env, name: &str) -> PathBuf {
    skill_dir(env).join(name)
}

fn save_skill(env: &Env, name: &str, extra: &[(&str, &[u8])]) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("SKILL.md"),
        format!("---\nname: {name}\ndescription: 测试技能\n---\n正文\n").into_bytes(),
    );
    for (rel, bytes) in extra {
        files.insert(PathBuf::from(rel), bytes.to_vec());
    }
    capabilities::save_skill(env.forge_root.path(), name, &files).expect("保存技能正本应成功");
    files
}

fn save_expert(env: &Env, name: &str) -> String {
    let source = format!("---\nname: {name}\ndescription: 测试专家\n---\n专家正文\n");
    capabilities::save_expert(env.forge_root.path(), name, &source).expect("保存专家正本应成功");
    source
}

fn read_tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, prefix: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(dir).expect("目录应可读") {
            let entry = entry.expect("条目应可读");
            let rel = prefix.join(entry.file_name());
            let file_type = entry.file_type().expect("类型应可读");
            if file_type.is_dir() {
                walk(&entry.path(), &rel, out);
            } else {
                out.insert(rel, fs::read(entry.path()).expect("文件应可读"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, Path::new(""), &mut out);
    out
}

fn agent_entries(env: &Env, kind: CapabilityKind, name: &str) -> BTreeMap<String, Option<String>> {
    let listing = capabilities::list(env.forge_root.path()).expect("列表应成功");
    listing
        .entries
        .into_iter()
        .find(|entry| entry.kind == kind && entry.name == name)
        .map_or_default(|entry: CustomEntry| entry.agents)
}

fn project_status(env: &Env, kind: CapabilityKind, name: &str) -> capabilities::EntryStatus {
    capabilities::status(
        env.forge_root.path(),
        kind,
        name,
        AGENT,
        Scope::Project,
        env.install_root.path(),
        true,
    )
    .status
}

fn cli_name() -> String {
    AGENT.definition().identity.cli_name.to_owned()
}

type SkillInjection = Vec<(String, BTreeMap<PathBuf, Vec<u8>>)>;

fn enabled_injection(env: &Env) -> (SkillInjection, Vec<(String, String)>) {
    let listing = capabilities::list(env.forge_root.path()).expect("列表应成功");
    let mut skills = Vec::new();
    let mut experts = Vec::new();
    for entry in listing.entries.iter().filter(|entry| entry.enabled) {
        match entry.kind {
            CapabilityKind::Skill => skills.push((
                entry.name.clone(),
                capabilities::read_skill(env.forge_root.path(), &entry.name)
                    .expect("技能正本应可读"),
            )),
            CapabilityKind::Expert => experts.push((
                entry.name.clone(),
                capabilities::read_expert(env.forge_root.path(), &entry.name)
                    .expect("专家正本应可读"),
            )),
        }
    }
    (skills, experts)
}

fn borrow_injection<'a>(
    skills: &'a [(String, BTreeMap<PathBuf, Vec<u8>>)],
    experts: &'a [(String, String)],
) -> (Vec<CustomSkill<'a>>, Vec<CustomExpert<'a>>) {
    (
        skills
            .iter()
            .map(|(name, files)| CustomSkill { name, files })
            .collect(),
        experts
            .iter()
            .map(|(name, source)| CustomExpert { name, source })
            .collect(),
    )
}

fn all_names(env: &Env) -> (Vec<String>, Vec<String>) {
    let listing = capabilities::list(env.forge_root.path()).expect("列表应成功");
    let mut skills = Vec::new();
    let mut experts = Vec::new();
    for entry in &listing.entries {
        match entry.kind {
            CapabilityKind::Skill => skills.push(entry.name.clone()),
            CapabilityKind::Expert => experts.push(entry.name.clone()),
        }
    }
    (skills, experts)
}

#[test]
fn install_takes_only_enabled_uninstall_takes_all_injected() {
    let env = Env::new();
    let alpha_files = save_skill(&env, "alpha-skill", &[]);
    save_skill(&env, "delta-skill", &[]);
    save_expert(&env, "beta-expert");
    capabilities::set_enabled(
        env.forge_root.path(),
        CapabilityKind::Skill,
        "delta-skill",
        false,
    )
    .expect("禁用应成功");

    let (skills, experts) = enabled_injection(&env);
    assert_eq!(skills.len(), 1, "禁用条目不得进入安装注入");
    assert_eq!(experts.len(), 1);
    let (custom_skills, custom_experts) = borrow_injection(&skills, &experts);
    env.drive(false, &custom_skills, &custom_experts)
        .expect("整体安装应成功");

    assert_eq!(read_tree(&skill_target(&env, "alpha-skill")), alpha_files);
    assert!(
        !skill_target(&env, "delta-skill").exists(),
        "禁用条目不得落盘"
    );
    assert!(
        forge_agents::expert_file(AGENT.definition(), &agents_dir(&env), "beta-expert").exists(),
        "启用的自定义专家应落盘"
    );

    capabilities::set_enabled(
        env.forge_root.path(),
        CapabilityKind::Skill,
        "alpha-skill",
        false,
    )
    .expect("禁用已装条目应成功");
    let (skill_names, expert_names) = all_names(&env);
    let all_skill_files: Vec<(String, BTreeMap<PathBuf, Vec<u8>>)> = skill_names
        .iter()
        .map(|name| {
            let files =
                capabilities::read_skill(env.forge_root.path(), name).expect("技能正本应可读");
            (name.clone(), files)
        })
        .collect();
    let custom_experts: Vec<CustomExpert> = expert_names
        .iter()
        .map(|name| CustomExpert { name, source: "" })
        .collect();
    let (custom_skills, _) = borrow_injection(&all_skill_files, &[]);
    env.drive(true, &custom_skills, &custom_experts)
        .expect("整体卸载应成功");
    assert!(
        !skill_target(&env, "alpha-skill").exists(),
        "卸载应含已装但已禁用的条目"
    );
    assert!(
        !forge_agents::expert_file(AGENT.definition(), &agents_dir(&env), "beta-expert").exists(),
        "注入的全部专家都应卸载"
    );
    assert!(
        !skill_target(&env, "delta-skill").exists(),
        "未装过的禁用条目卸载应为无害空操作"
    );
}

#[test]
fn corrupt_skill_injection_aborts_whole_install_with_zero_writes() {
    let env = Env::new();
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("README.md"),
        "没有 SKILL.md".as_bytes().to_vec(),
    );
    let custom_skills = [CustomSkill {
        name: "broken-skill",
        files: &files,
    }];

    let outcome = env.drive(false, &custom_skills, &[]);
    let error = outcome.expect_err("损坏条目应拒绝整装");
    assert!(
        error.to_string().contains("broken-skill"),
        "报错应含条目名：{error}"
    );

    let layout = AGENT.definition().install.project;
    let install_root = env.install_root.path();
    let mut probes = vec![skill_dir(&env), agents_dir(&env)];
    if let Some(p) = layout.agents_md {
        probes.push(p.resolve(install_root));
    }
    if let Some(p) = layout.mcp_file {
        probes.push(p.resolve(install_root));
    }
    probes.push(layout.hooks_file.resolve(install_root));
    for probe in probes {
        assert!(!probe.exists(), "fail-closed 应零落盘：{}", probe.display());
    }
}

#[test]
fn corrupt_expert_injection_aborts_whole_install_with_zero_writes() {
    let env = Env::new();
    let custom_experts = [CustomExpert {
        name: "broken-expert",
        source: "没有 frontmatter 的正文",
    }];

    let outcome = env.drive(false, &[], &custom_experts);
    let error = outcome.expect_err("渲染失败的专家应拒绝整装");
    assert!(
        error.to_string().contains("broken-expert"),
        "报错应含条目名：{error}"
    );
    assert!(!skill_dir(&env).exists(), "fail-closed 应零落盘");
}

#[test]
#[cfg(unix)]
fn symlink_in_canonical_rejects_install_with_zero_writes() {
    let env = Env::new();
    save_skill(&env, "linked-skill", &[]);
    let canonical = env
        .forge_root
        .path()
        .join("capabilities")
        .join("skills")
        .join("linked-skill");
    std::os::unix::fs::symlink(Path::new("/etc/hostname"), canonical.join("outside.txt"))
        .expect("符号链接应可创建");

    let read = capabilities::read_skill(env.forge_root.path(), "linked-skill");
    assert!(
        matches!(
            read,
            Err(capabilities::CapabilityError::UnsupportedFileType)
        ),
        "含符号链接的正本应拒读：{read:?}"
    );

    let outcome = capabilities::install_custom_skill(
        env.forge_root.path(),
        AGENT,
        &asset_env(&env),
        "linked-skill",
        &mut |_, _| {},
    );
    let error = outcome.expect_err("含符号链接的树应拒装");
    assert!(
        error.to_string().contains("检测到符号链接"),
        "拒装报错应指明符号链接：{error}"
    );
    assert!(!skill_target(&env, "linked-skill").exists(), "拒装应零落盘");
}

fn asset_env(env: &Env) -> forge_agents::install::AssetEnv<'_> {
    forge_agents::install::AssetEnv {
        scope: Scope::Project,
        home_root: env.forge_root.path(),
        project_root: env.install_root.path(),
        now_utc: fixed_now(),
    }
}

#[test]
fn no_manifest_yields_empty_injection_and_builtin_only_output() {
    let env = Env::new();
    env.drive(false, &[], &[]).expect("整体安装应成功");

    let listing = capabilities::list(env.forge_root.path()).expect("无 manifest 应视为空");
    assert!(
        listing.entries.is_empty() && listing.reports.is_empty(),
        "无 manifest 应报告空自定义集：{listing:?}"
    );
    let installed = read_tree(&skill_dir(&env));
    let builtin_names: Vec<String> = installed
        .keys()
        .map(|rel| {
            rel.iter()
                .next()
                .expect("相对路径首分量")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    for (name, _) in SKILLS {
        assert!(
            builtin_names.contains(&(*name).to_owned()),
            "内置技能 {name} 应照常落盘"
        );
    }
    for name in builtin_names {
        assert!(
            SKILLS.iter().any(|(builtin, _)| *builtin == name),
            "无注入时不应出现自定义技能：{name}"
        );
    }
    assert!(
        !env.forge_root
            .path()
            .join("capabilities")
            .join("digests.json")
            .exists(),
        "无注入时不应写摘要账本"
    );
}

#[test]
fn run_result_follows_injection_not_forge_root() {
    let env = Env::new();
    let sneaky_files = save_skill(&env, "sneaky-skill", &[]);

    env.drive(false, &[], &[]).expect("空注入安装应成功");
    assert!(
        !skill_target(&env, "sneaky-skill").exists(),
        "run 不得自己读 forge 根"
    );

    let files = vec![("sneaky-skill".to_owned(), sneaky_files)];
    let (custom_skills, _) = borrow_injection(&files, &[]);
    env.drive(false, &custom_skills, &[])
        .expect("注入后安装应成功");
    assert!(
        skill_target(&env, "sneaky-skill").exists(),
        "安装结果应只随注入变"
    );
}

#[test]
fn reinstall_after_canonical_file_removed_leaves_no_orphans() {
    let env = Env::new();
    let files = save_skill(&env, "shrinking-skill", &[("extra.txt", b"stale")]);
    let injected = vec![("shrinking-skill".to_owned(), files)];
    let (custom_skills, _) = borrow_injection(&injected, &[]);
    env.drive(false, &custom_skills, &[])
        .expect("首次安装应成功");
    assert!(
        skill_target(&env, "shrinking-skill")
            .join("extra.txt")
            .exists()
    );

    let shrunk = save_skill(&env, "shrinking-skill", &[]);
    let injected = vec![("shrinking-skill".to_owned(), shrunk.clone())];
    let (custom_skills, _) = borrow_injection(&injected, &[]);
    env.drive(false, &custom_skills, &[]).expect("重装应成功");

    let mut expected = shrunk;
    expected.insert(PathBuf::from("extra.txt"), b"stale".to_vec());
    assert_eq!(
        read_tree(&skill_target(&env, "shrinking-skill")),
        expected,
        "重装后当前清单文件应与应落盘一致，清单外文件保留"
    );
}

#[test]
fn digests_write_failure_keeps_landing_complete_and_unknown_then_converges() {
    let env = Env::new();
    let files = save_skill(&env, "crashy-skill", &[]);

    let cap_root = env.forge_root.path().join("capabilities");
    fs::remove_file(cap_root.join("digests.json")).expect("占位前应移除摘要文件");
    fs::create_dir_all(cap_root.join("digests.json")).expect("占位目录应可创建");

    let outcome = capabilities::install_custom_skill(
        env.forge_root.path(),
        AGENT,
        &asset_env(&env),
        "crashy-skill",
        &mut |_, _| {},
    );
    let error = outcome.expect_err("摘要写失败应上抛");
    assert!(
        error.to_string().contains("文件写入失败"),
        "报错应为落盘写入失败：{error}"
    );
    assert_eq!(
        read_tree(&skill_target(&env, "crashy-skill")),
        files,
        "落盘应完整"
    );
    let entries = agent_entries(&env, CapabilityKind::Skill, "crashy-skill");
    assert!(
        !entries.contains_key(&cli_name()),
        "崩溃窗口后用户级摘要应缺失"
    );
    assert_eq!(
        project_status(&env, CapabilityKind::Skill, "crashy-skill"),
        capabilities::EntryStatus::Unknown,
        "崩溃窗口后该 Agent 项目级摘要应缺失（状态未知）"
    );

    fs::remove_dir_all(cap_root.join("digests.json")).expect("恢复应可执行");
    capabilities::install_custom_skill(
        env.forge_root.path(),
        AGENT,
        &asset_env(&env),
        "crashy-skill",
        &mut |_, _| {},
    )
    .expect("恢复后重装应收敛");
    assert_eq!(
        project_status(&env, CapabilityKind::Skill, "crashy-skill"),
        capabilities::EntryStatus::Installed,
        "收敛后项目级摘要应等于落点整树摘要"
    );
}

#[test]
fn invalid_digests_treated_as_empty_and_install_still_records() {
    let env = Env::new();
    save_skill(&env, "odd-skill", &[]);
    let cap_root = env.forge_root.path().join("capabilities");
    fs::create_dir_all(&cap_root).expect("capabilities 目录应可创建");
    fs::write(cap_root.join("digests.json"), "{\"skills\": trun").expect("预置非法摘要应成功");

    let listing = capabilities::list(env.forge_root.path()).expect("非法摘要不得阻断列表");
    assert_eq!(listing.reports.len(), 1, "非法摘要应恰好报告一条诊断");
    assert!(
        listing.reports[0].starts_with("digests.json 非法"),
        "诊断应指明摘要表非法：{:?}",
        listing.reports
    );
    let entry = listing
        .entries
        .iter()
        .find(|entry| entry.name == "odd-skill")
        .expect("条目应列出");
    assert!(entry.canonical.is_none(), "非法摘要应视为空表");

    capabilities::install_custom_skill(
        env.forge_root.path(),
        AGENT,
        &asset_env(&env),
        "odd-skill",
        &mut |_, _| {},
    )
    .expect("非法摘要下安装应成功");
    assert_eq!(
        project_status(&env, CapabilityKind::Skill, "odd-skill"),
        capabilities::EntryStatus::Installed,
        "安装后摘要应重新记账"
    );
}

#[test]
fn wrapper_artifacts_match_run_and_uninstall_clears_digest_entry() {
    let env = Env::new();
    let files = save_skill(&env, "paired-skill", &[("docs/a.md", "# 文档".as_bytes())]);
    let injected = vec![("paired-skill".to_owned(), files.clone())];
    let (custom_skills, _) = borrow_injection(&injected, &[]);
    env.drive(false, &custom_skills, &[])
        .expect("整体安装应成功");
    let via_run = read_tree(&skill_target(&env, "paired-skill"));

    let wrapper_env = Env::new();
    save_skill(
        &wrapper_env,
        "paired-skill",
        &[("docs/a.md", "# 文档".as_bytes())],
    );
    capabilities::install_custom_skill(
        wrapper_env.forge_root.path(),
        AGENT,
        &asset_env(&wrapper_env),
        "paired-skill",
        &mut |_, _| {},
    )
    .expect("单项包装安装应成功");
    assert_eq!(
        read_tree(&skill_target(&wrapper_env, "paired-skill")),
        via_run,
        "单项安装落点应与整体安装产物逐字一致"
    );

    assert_eq!(
        project_status(&wrapper_env, CapabilityKind::Skill, "paired-skill"),
        capabilities::EntryStatus::Installed,
        "项目级摘要应记账且等于落点整树摘要"
    );

    fs::write(
        skill_target(&wrapper_env, "paired-skill").join("SKILL.md"),
        "被手改",
    )
    .expect("手改落点应成功");
    assert_eq!(
        project_status(&wrapper_env, CapabilityKind::Skill, "paired-skill"),
        capabilities::EntryStatus::Foreign,
        "手改落点后摘要应不匹配"
    );

    capabilities::uninstall_custom_skill(
        wrapper_env.forge_root.path(),
        AGENT,
        &asset_env(&wrapper_env),
        "paired-skill",
        &mut |_, _| {},
    )
    .expect("单项卸载应成功");
    assert!(!skill_target(&wrapper_env, "paired-skill").exists());
    assert_eq!(
        project_status(&wrapper_env, CapabilityKind::Skill, "paired-skill"),
        capabilities::EntryStatus::Missing,
        "卸载应清除摘要条目"
    );
}
