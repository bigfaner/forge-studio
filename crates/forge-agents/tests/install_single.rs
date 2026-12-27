//! forge_agents::install 单项入口的集成测试：tempdir 作用户目录与项目目录，
//! AssetEnv 注入作用域、两个根与时钟；只触技能与专家落点，不触 MCP、hooks、permissions、托管块。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use tempfile::TempDir;

use forge_agents::{
    Agent, EXPERTS, HookEntry, SKILLS, Scope, expert_file,
    install::{
        AssetEnv, ExpertRef, InstallError, InstallRequest, McpEnv, SkillRef, install_expert,
        install_hook_entry, install_mcp, install_skill, remove_external_expert,
        remove_external_skill, run, uninstall_expert, uninstall_hook_entry, uninstall_mcp,
        uninstall_skill,
    },
    render_expert, render_skill_files, tree_digest,
};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use serde_json::{Value, json};

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
        .single()
        .expect("固定时间应有效")
}

struct Env {
    home: TempDir,
    project: TempDir,
}

impl Env {
    fn new() -> Self {
        Self {
            home: TempDir::new().expect("临时 HOME"),
            project: TempDir::new().expect("临时项目"),
        }
    }

    fn asset_env(&self, scope: Scope) -> AssetEnv<'_> {
        AssetEnv {
            scope,
            home_root: self.home.path(),
            project_root: self.project.path(),
            now_utc: fixed_now(),
        }
    }
}

fn lines(act: impl FnOnce(&mut dyn FnMut(bool, &str))) -> Vec<(bool, String)> {
    let mut lines = Vec::new();
    act(&mut |ok, line| lines.push((ok, line.to_owned())));
    lines
}

fn layout(agent: Agent, scope: Scope) -> forge_agents::Layout {
    let def = agent.definition();
    if scope == Scope::Project {
        def.install.project
    } else {
        def.install.user
    }
}

fn scope_root(env: &Env, scope: Scope) -> &Path {
    if scope == Scope::Project {
        env.project.path()
    } else {
        env.home.path()
    }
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

fn sample_files() -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        PathBuf::from("SKILL.md"),
        "---\nname: my-skill\n---\n正文\n".as_bytes().to_vec(),
    );
    files.insert(
        PathBuf::from("scripts/run.sh"),
        vec![
            0x23, 0x21, 0x2f, 0x62, 0x69, 0x6e, 0x2f, 0x73, 0x68, 0x0a, 0xff, 0xfe, 0x01,
        ],
    );
    files.insert(
        PathBuf::from("refs/notes/a.md"),
        "# 笔记\n".as_bytes().to_vec(),
    );
    files
}

#[test]
fn custom_skill_install_is_byte_exact_and_digest_matches_tree() {
    let env = Env::new();
    let agent = Agent::Codex;
    let files = sample_files();

    let lines = lines(|emit| {
        let digest = install_skill(
            agent,
            &env.asset_env(Scope::User),
            &SkillRef::Custom {
                name: "my-skill",
                files: &files,
            },
            emit,
        )
        .expect("自定义技能安装应成功");
        let target_tree = read_tree(
            &layout(agent, Scope::User)
                .skill_dir
                .resolve(scope_root(&env, Scope::User))
                .join("my-skill"),
        );
        assert_eq!(
            digest.rendered_sha256,
            tree_digest(&target_tree),
            "返回摘要应等于落点整树摘要"
        );
    });

    assert_eq!(
        lines,
        vec![(true, "已安装技能：my-skill".to_owned())],
        "安装报告应逐行归属 stdout"
    );
    let target = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User))
        .join("my-skill");
    assert_eq!(read_tree(&target), files, "落点整树应与正本字节一致");
}

#[test]
fn custom_skill_uninstall_removes_whole_tree() {
    let env = Env::new();
    let agent = Agent::Codex;
    let files = sample_files();

    install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("安装应成功");
    let manifest: Vec<PathBuf> = files.keys().cloned().collect();
    let lines = lines(|emit| {
        uninstall_skill(
            agent,
            &env.asset_env(Scope::User),
            "my-skill",
            &manifest,
            emit,
        )
        .expect("卸载应成功");
    });

    assert_eq!(lines, vec![(true, "已卸载技能：my-skill".to_owned())]);
    let target = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User))
        .join("my-skill");
    assert!(!target.exists(), "卸载后落点目录不应存在");
}

#[test]
fn custom_expert_install_uninstall_roundtrip_matches_rendered_source() {
    let env = Env::new();
    let agent = Agent::Codex;
    let def = agent.definition();
    let source = "---\nname: my-expert\ndescription: 自定义专家\n---\n自定义专家正文\n";
    let agents_dir = layout(agent, Scope::User)
        .agents_dir
        .resolve(scope_root(&env, Scope::User));

    let rendered_expected = render_expert(def, source).expect("渲染应成功");
    let digest = install_expert(
        agent,
        &env.asset_env(Scope::User),
        &ExpertRef::Custom {
            name: "my-expert",
            source,
        },
        &mut |_, _| {},
    )
    .expect("自定义专家安装应成功");
    let target = expert_file(def, &agents_dir, "my-expert");
    assert_eq!(
        fs::read_to_string(&target).expect("专家文件应存在"),
        rendered_expected,
        "自定义专家落点应为渲染产物"
    );
    assert_eq!(
        digest.rendered_sha256,
        hex_sha256(rendered_expected.as_bytes()),
        "返回摘要应为渲染字节的 sha256"
    );

    uninstall_expert(
        agent,
        &env.asset_env(Scope::User),
        "my-expert",
        &mut |_, _| {},
    )
    .expect("卸载应成功");
    assert!(!target.exists(), "卸载后专家文件不应存在");
}

#[test]
fn install_rejects_entry_point_file_without_writing() {
    let env = Env::new();
    let agent = Agent::Codex;
    let skill_dir = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User));
    fs::create_dir_all(&skill_dir).expect("建目录");
    let target = skill_dir.join("my-skill");
    fs::write(&target, "占位普通文件".as_bytes()).expect("种入普通文件");

    let err = install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &sample_files(),
        },
        &mut |_, _| {},
    )
    .expect_err("落点为普通文件应拒装");

    let InstallError::Io(e) = &err else {
        panic!("应归为 IO 错误：{err:?}");
    };
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
    assert!(
        err.to_string().contains("my-skill"),
        "报告应含条目名：{err}"
    );
    assert_eq!(
        fs::read(&target).expect("原文件应保留"),
        "占位普通文件".as_bytes(),
        "拒装应零落盘"
    );
}

#[test]
#[cfg(unix)]
fn install_rejects_symlink_in_target_tree_without_writing() {
    use std::os::unix::fs::symlink;

    let env = Env::new();
    let agent = Agent::Codex;
    let skill_dir = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User));
    let target = skill_dir.join("my-skill");
    fs::create_dir_all(&target).expect("建目录");
    fs::write(target.join("SKILL.md"), "旧内容".as_bytes()).expect("种入旧文件");
    symlink("/etc/hostname", target.join("escape")).expect("创建符号链接需开发者环境");

    let err = install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &sample_files(),
        },
        &mut |_, _| {},
    )
    .expect_err("落点含符号链接应拒装");

    assert!(
        err.to_string().contains("my-skill"),
        "报告应含条目名：{err}"
    );
    assert_eq!(
        fs::read_to_string(target.join("SKILL.md")).expect("旧文件应保留"),
        "旧内容",
        "拒装应零落盘"
    );
}

#[test]
fn reinstall_replaces_modified_tree_and_backs_up_on_project_scope() {
    let env = Env::new();
    let agent = Agent::Codex;
    let files = sample_files();
    let skill_dir = layout(agent, Scope::Project)
        .skill_dir
        .resolve(scope_root(&env, Scope::Project));
    let target = skill_dir.join("my-skill");

    install_skill(
        agent,
        &env.asset_env(Scope::Project),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("首次安装应成功");
    fs::write(target.join("SKILL.md"), "被人手改\n".as_bytes()).expect("手改落点");
    fs::create_dir_all(target.join("extra")).expect("种入多余子目录");
    fs::write(target.join("extra/orphan.txt"), "孤儿".as_bytes()).expect("种入孤儿文件");

    let lines = lines(|emit| {
        install_skill(
            agent,
            &env.asset_env(Scope::Project),
            &SkillRef::Custom {
                name: "my-skill",
                files: &files,
            },
            emit,
        )
        .expect("重装应成功");
    });
    let mut expected = files.clone();
    expected.insert(
        PathBuf::from("extra/orphan.txt"),
        "孤儿".as_bytes().to_vec(),
    );
    assert_eq!(
        read_tree(&target),
        expected,
        "重装后托管文件应覆盖为应落盘内容，且保留清单外用户自建文件"
    );

    let backup = env
        .project
        .path()
        .join(".forge")
        .join("backup")
        .join("codex")
        .join("2026-12-15T10-30-45Z");
    assert!(backup.exists(), "项目级冲突应产生备份目录");
    assert_eq!(
        fs::read_to_string(backup.join("skills").join("my-skill").join("SKILL.md"))
            .expect("备份应存在"),
        "被人手改\n",
        "备份应含被替换的旧文件"
    );
    assert!(
        lines
            .iter()
            .any(|(ok, line)| *ok && line.starts_with("已备份冲突技能到：")),
        "报告应含备份行"
    );
}

#[test]
fn user_scope_reinstall_replaces_modified_tree_without_backup_dir() {
    let env = Env::new();
    let agent = Agent::Codex;
    let files = sample_files();
    let skill_dir = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User));
    let target = skill_dir.join("my-skill");

    install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("首次安装应成功");
    fs::write(target.join("SKILL.md"), "被人手改\n".as_bytes()).expect("手改落点");
    fs::create_dir_all(target.join("extra")).expect("种入多余子目录");
    fs::write(target.join("extra/orphan.txt"), "孤儿".as_bytes()).expect("种入孤儿文件");

    install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("重装应成功");
    let mut expected = files.clone();
    expected.insert(
        PathBuf::from("extra/orphan.txt"),
        "孤儿".as_bytes().to_vec(),
    );
    assert_eq!(
        read_tree(&target),
        expected,
        "用户级重装后托管文件应覆盖为应落盘内容，且保留清单外用户自建文件"
    );
    assert!(
        !env.home.path().join(".forge").join("backup").exists(),
        "用户级重装不应产生项目备份目录"
    );
}

#[test]
fn builtin_single_install_restores_unmanaged_files_and_updates_managed() {
    let env = Env::new();
    let agent = Agent::Codex;
    let scope = Scope::User;
    let skill_name = SKILLS[0].0;
    let def = agent.definition();
    let target = layout(agent, scope)
        .skill_dir
        .resolve(scope_root(&env, scope))
        .join(skill_name);

    install_skill(
        agent,
        &env.asset_env(scope),
        &SkillRef::Builtin { name: skill_name },
        &mut |_, _| {},
    )
    .expect("首次安装应成功");
    fs::create_dir_all(target.join("refs")).expect("建非托管子目录");
    fs::write(target.join("refs/user-notes.md"), "用户笔记\n".as_bytes()).expect("种入非托管文件");
    fs::create_dir_all(target.join("extra")).expect("建非托管子目录");
    fs::write(target.join("extra/keep.bin"), [0xff, 0x00, 0x7f]).expect("种入非托管二进制");
    fs::write(target.join("SKILL.md"), "被人手改\n".as_bytes()).expect("手改托管文件");

    install_skill(
        agent,
        &env.asset_env(scope),
        &SkillRef::Builtin { name: skill_name },
        &mut |_, _| {},
    )
    .expect("重装应成功");

    assert_eq!(
        fs::read(target.join("refs/user-notes.md")).expect("非托管文件应保留"),
        "用户笔记\n".as_bytes(),
        "非托管文件应原样补回"
    );
    assert_eq!(
        fs::read(target.join("extra/keep.bin")).expect("非托管二进制应保留"),
        vec![0xff, 0x00, 0x7f],
        "非托管二进制应逐字节补回"
    );
    let rendered: BTreeMap<PathBuf, Vec<u8>> = render_skill_files(def, SKILLS[0].1)
        .expect("渲染应成功")
        .iter()
        .map(|(rel, text)| (rel.clone(), text.as_bytes().to_vec()))
        .collect();
    for (rel, content) in &rendered {
        assert_eq!(
            fs::read(target.join(rel)).expect("托管文件应存在"),
            *content,
            "托管文件应更新为本次渲染结果：{}",
            rel.display()
        );
    }
    let mut expected = rendered;
    expected.insert(
        PathBuf::from("refs/user-notes.md"),
        "用户笔记\n".as_bytes().to_vec(),
    );
    expected.insert(PathBuf::from("extra/keep.bin"), vec![0xff, 0x00, 0x7f]);
    assert_eq!(
        read_tree(&target),
        expected,
        "重装后落点应为托管渲染树加补回的非托管文件"
    );
}

#[test]
fn single_entry_does_not_touch_hooks_mcp_permissions_or_managed_block() {
    let env = Env::new();
    let agent = Agent::Codex;
    let scope = Scope::User;
    let lay = layout(agent, scope);
    let root = scope_root(&env, scope);
    let mut sentinels: Vec<(PathBuf, String)> = Vec::new();
    for (label, path) in [
        ("hooks", lay.hooks_file.resolve(root)),
        (
            "mcp",
            lay.mcp_file.expect("codex 应有 MCP 配置").resolve(root),
        ),
        (
            "block",
            lay.agents_md.expect("codex 应有指令文件").resolve(root),
        ),
    ] {
        fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
        fs::write(&path, format!("{label} 哨兵\n")).expect("种入哨兵");
        sentinels.push((path, format!("{label} 哨兵\n")));
    }

    install_skill(
        agent,
        &env.asset_env(scope),
        &SkillRef::Custom {
            name: "my-skill",
            files: &sample_files(),
        },
        &mut |_, _| {},
    )
    .expect("技能安装应成功");
    install_expert(
        agent,
        &env.asset_env(scope),
        &ExpertRef::Custom {
            name: "my-expert",
            source: "---\nname: my-expert\ndescription: 自定义专家\n---\n正文\n",
        },
        &mut |_, _| {},
    )
    .expect("专家安装应成功");

    for (path, content) in sentinels {
        assert_eq!(
            fs::read_to_string(&path).expect("哨兵文件应保留"),
            content,
            "瘦身环境不得触碰 {}",
            path.display()
        );
    }
}

#[test]
fn project_scope_installs_to_project_only_and_uninstall_preserves_user_level() {
    let env = Env::new();
    let agent = Agent::Codex;
    let def = agent.definition();
    let files = sample_files();
    let user_skill_dir = layout(agent, Scope::User)
        .skill_dir
        .resolve(scope_root(&env, Scope::User))
        .join("my-skill");
    let project_skill_dir = layout(agent, Scope::Project)
        .skill_dir
        .resolve(scope_root(&env, Scope::Project))
        .join("my-skill");
    let user_expert_file = expert_file(
        def,
        &layout(agent, Scope::User)
            .agents_dir
            .resolve(scope_root(&env, Scope::User)),
        "my-expert",
    );
    let project_expert_file = expert_file(
        def,
        &layout(agent, Scope::Project)
            .agents_dir
            .resolve(scope_root(&env, Scope::Project)),
        "my-expert",
    );

    install_skill(
        agent,
        &env.asset_env(Scope::User),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("用户级安装应成功");
    install_skill(
        agent,
        &env.asset_env(Scope::Project),
        &SkillRef::Custom {
            name: "my-skill",
            files: &files,
        },
        &mut |_, _| {},
    )
    .expect("项目级安装应成功");
    install_expert(
        agent,
        &env.asset_env(Scope::User),
        &ExpertRef::Custom {
            name: "my-expert",
            source: "---\nname: my-expert\ndescription: 自定义专家\n---\n正文\n",
        },
        &mut |_, _| {},
    )
    .expect("用户级专家安装应成功");
    install_expert(
        agent,
        &env.asset_env(Scope::Project),
        &ExpertRef::Custom {
            name: "my-expert",
            source: "---\nname: my-expert\ndescription: 自定义专家\n---\n正文\n",
        },
        &mut |_, _| {},
    )
    .expect("项目级专家安装应成功");

    assert!(project_skill_dir.is_dir(), "项目级技能应落项目目录");
    assert!(project_expert_file.is_file(), "项目级专家应落项目目录");

    let manifest: Vec<PathBuf> = files.keys().cloned().collect();
    lines(|emit| {
        uninstall_skill(
            agent,
            &env.asset_env(Scope::Project),
            "my-skill",
            &manifest,
            emit,
        )
        .expect("项目级卸载应成功");
        uninstall_expert(agent, &env.asset_env(Scope::Project), "my-expert", emit)
            .expect("项目级专家卸载应成功");
    });

    assert!(!project_skill_dir.exists(), "项目级卸载应移除项目落点");
    assert!(!project_expert_file.exists(), "项目级卸载应移除项目落点");
    assert!(user_skill_dir.is_dir(), "项目级卸载不应触碰用户级技能落点");
    assert!(
        user_expert_file.is_file(),
        "项目级卸载不应触碰用户级专家落点"
    );
}

#[derive(Default)]
struct FakeRunner;

impl CommandRunner for FakeRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

fn drive_run(env: &Env, agent: Agent, scope: Scope, uninstall: bool) {
    let exe = env.home.path().join("bin").join("forge");
    let request = InstallRequest {
        scope,
        uninstall,
        forge_home: env.home.path(),
        home_root: env.home.path(),
        project_root: env.project.path(),
        exe: &exe,
        runner: &FakeRunner,
        claude_command: None,
        now_utc: fixed_now(),
        eager_tool_names: &[],
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    run(agent, &request, &mut |_, _| {}).expect("整体安装/卸载应成功");
}

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[test]
fn builtin_single_install_matches_run_install_artifacts_byte_for_byte() {
    let env = Env::new();
    let agent = Agent::Codex;
    let scope = Scope::User;
    let skill_name = SKILLS[0].0;
    let expert_name = EXPERTS[0].0;
    let def = agent.definition();
    let root = scope_root(&env, scope);
    let skill_target = layout(agent, scope)
        .skill_dir
        .resolve(root)
        .join(skill_name);
    let expert_target = expert_file(
        def,
        &layout(agent, scope).agents_dir.resolve(root),
        expert_name,
    );

    drive_run(&env, agent, scope, false);
    let snapshot = read_tree(&skill_target);
    let expert_snapshot = fs::read_to_string(&expert_target).expect("专家文件应存在");

    drive_run(&env, agent, scope, true);
    assert!(!skill_target.exists(), "整体卸载后技能落点应清场");

    let skill_digest = install_skill(
        agent,
        &env.asset_env(scope),
        &SkillRef::Builtin { name: skill_name },
        &mut |_, _| {},
    )
    .expect("内置技能单项安装应成功");
    install_expert(
        agent,
        &env.asset_env(scope),
        &ExpertRef::Builtin { name: expert_name },
        &mut |_, _| {},
    )
    .expect("内置专家单项安装应成功");

    assert_eq!(
        read_tree(&skill_target),
        snapshot,
        "单项安装与整体安装的技能落点应逐字一致"
    );
    assert_eq!(
        fs::read_to_string(&expert_target).expect("专家文件应存在"),
        expert_snapshot,
        "单项安装与整体安装的专家落点应逐字一致"
    );
    let rendered = render_skill_files(def, SKILLS[0].1).expect("渲染应成功");
    let rendered_bytes: BTreeMap<PathBuf, Vec<u8>> = rendered
        .iter()
        .map(|(rel, text)| (rel.clone(), text.as_bytes().to_vec()))
        .collect();
    assert_eq!(tree_digest(&rendered_bytes), tree_digest(&snapshot));
    assert_eq!(skill_digest.rendered_sha256, tree_digest(&snapshot));
}

#[derive(Default)]
struct CaptureRunner {
    calls: std::sync::Mutex<Vec<(String, Vec<String>)>>,
}

impl CommandRunner for CaptureRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        self.calls.lock().expect("lock").push((
            program.to_owned(),
            args.iter().map(|s| (*s).to_owned()).collect(),
        ));
        Ok(RunOutput {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

fn read_json_file(path: &Path) -> Value {
    let text = fs::read_to_string(path).expect("JSON 文件应存在");
    serde_json::from_str(&text).expect("应为合法 JSON")
}

#[test]
fn single_hook_entry_hooks_key_preserves_siblings_and_codex_keeps_empty_hooks() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");

    let claude_hooks = layout(Agent::ClaudeCode, Scope::User)
        .hooks_file
        .resolve(env.home.path());
    fs::create_dir_all(claude_hooks.parent().expect("parent")).expect("mkdir");
    fs::write(
        &claude_hooks,
        serde_json::to_string_pretty(&json!({
            "hooks": {
                "PreToolUse": [{ "matcher": "Other", "hooks": [{ "type": "command", "command": "ext-cmd" }] }]
            },
            "theme": "dark"
        }))
        .expect("serialize"),
    )
    .expect("seed");

    install_hook_entry(
        Agent::ClaudeCode,
        Scope::User,
        env.home.path(),
        HookEntry::PreToolUse,
        exe,
        &mut |_, _| {},
    )
    .expect("install PreToolUse");
    let after_first = read_json_file(&claude_hooks);
    assert_eq!(after_first["theme"], json!("dark"));
    assert_eq!(
        after_first["hooks"]["PreToolUse"]
            .as_array()
            .expect("arr")
            .len(),
        2
    );
    assert!(after_first["hooks"].get("Stop").is_none());

    install_hook_entry(
        Agent::ClaudeCode,
        Scope::User,
        env.home.path(),
        HookEntry::Stop,
        exe,
        &mut |_, _| {},
    )
    .expect("install Stop");
    uninstall_hook_entry(
        Agent::ClaudeCode,
        Scope::User,
        env.home.path(),
        HookEntry::PreToolUse,
        &mut |_, _| {},
    )
    .expect("uninstall PreToolUse");
    let after_un = read_json_file(&claude_hooks);
    assert_eq!(
        after_un["hooks"]["PreToolUse"]
            .as_array()
            .expect("arr")
            .len(),
        1
    );
    assert_eq!(
        after_un["hooks"]["PreToolUse"][0]["matcher"],
        json!("Other")
    );
    assert_eq!(after_un["hooks"]["Stop"].as_array().expect("arr").len(), 1);

    let codex_hooks = layout(Agent::Codex, Scope::User)
        .hooks_file
        .resolve(env.home.path());
    install_hook_entry(
        Agent::Codex,
        Scope::User,
        env.home.path(),
        HookEntry::PreToolUse,
        exe,
        &mut |_, _| {},
    )
    .expect("install codex PreToolUse");
    uninstall_hook_entry(
        Agent::Codex,
        Scope::User,
        env.home.path(),
        HookEntry::PreToolUse,
        &mut |_, _| {},
    )
    .expect("uninstall codex PreToolUse");
    assert_eq!(read_json_file(&codex_hooks), json!({ "hooks": {} }));
}

#[test]
fn single_hook_entry_top_level_key_preserves_siblings_and_rejects_unsupported() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let agy_hooks = layout(Agent::Antigravity, Scope::Project)
        .hooks_file
        .resolve(env.project.path());
    fs::create_dir_all(agy_hooks.parent().expect("parent")).expect("mkdir");
    fs::write(
        &agy_hooks,
        serde_json::to_string_pretty(&json!({
            "forge-studio": {
                "Stop": [{ "type": "command", "command": "ext-stop" }]
            },
            "other": 42
        }))
        .expect("serialize"),
    )
    .expect("seed");

    install_hook_entry(
        Agent::Antigravity,
        Scope::Project,
        env.project.path(),
        HookEntry::PreToolUse,
        exe,
        &mut |_, _| {},
    )
    .expect("install PreToolUse");
    install_hook_entry(
        Agent::Antigravity,
        Scope::Project,
        env.project.path(),
        HookEntry::Stop,
        exe,
        &mut |_, _| {},
    )
    .expect("install Stop");
    let mid = read_json_file(&agy_hooks);
    assert_eq!(mid["other"], json!(42));
    assert_eq!(
        mid["forge-studio"]["Stop"].as_array().expect("arr").len(),
        2
    );
    assert_eq!(
        mid["forge-studio"]["PreToolUse"]
            .as_array()
            .expect("arr")
            .len(),
        1
    );

    uninstall_hook_entry(
        Agent::Antigravity,
        Scope::Project,
        env.project.path(),
        HookEntry::PreToolUse,
        &mut |_, _| {},
    )
    .expect("uninstall PreToolUse");
    uninstall_hook_entry(
        Agent::Antigravity,
        Scope::Project,
        env.project.path(),
        HookEntry::Stop,
        &mut |_, _| {},
    )
    .expect("uninstall Stop");
    let after = read_json_file(&agy_hooks);
    assert_eq!(
        after,
        json!({
            "forge-studio": {
                "Stop": [{ "type": "command", "command": "ext-stop" }]
            },
            "other": 42
        })
    );

    let err = install_hook_entry(
        Agent::Antigravity,
        Scope::Project,
        env.project.path(),
        HookEntry::WorkerStop,
        exe,
        &mut |_, _| {},
    )
    .expect_err("WorkerStop unsupported on Antigravity");
    assert!(matches!(err, InstallError::Io(e) if e.kind() == std::io::ErrorKind::InvalidInput));
}

#[test]
fn single_mcp_handles_registry_json_permissions_and_toml_fidelity() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let runner = CaptureRunner::default();

    install_mcp(
        Agent::ClaudeCode,
        &McpEnv {
            scope: Scope::User,
            root: env.home.path(),
            exe,
            forge_home: env.home.path(),
            claude_command: Some("claude"),
            eager_tool_names: &[],
            duplicate_override: None,
        },
        &runner,
        &mut |_, _| {},
    )
    .expect("claude user mcp install");
    uninstall_mcp(
        Agent::ClaudeCode,
        Scope::User,
        env.home.path(),
        &runner,
        Some("claude"),
        &mut |_, _| {},
    )
    .expect("claude user mcp uninstall");
    let calls = runner.calls.lock().expect("lock");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "claude");
    assert_eq!(
        calls[0].1,
        [
            "mcp",
            "add",
            "--scope",
            "user",
            "forge",
            "-e",
            &format!("FORGE_HOME={}", env.home.path().display()),
            "--",
            "/tmp/forge",
            "mcp",
        ],
        "-e 与 FORGE_HOME 键值作为独立参数传给 claude，位置在 -- 之前"
    );
    assert_eq!(calls[1].1, ["mcp", "remove", "forge"]);
    drop(calls);

    let agy_mcp = layout(Agent::Antigravity, Scope::User)
        .mcp_file
        .expect("mcp_file")
        .resolve(env.home.path());
    let agy_perm = layout(Agent::Antigravity, Scope::User)
        .permissions
        .expect("permissions")
        .resolve(env.home.path());
    fs::create_dir_all(agy_perm.parent().expect("parent")).expect("mkdir");
    fs::write(
        &agy_perm,
        serde_json::to_string_pretty(&json!({
            "permissions": { "allow": ["shell(ls)"] }
        }))
        .expect("serialize"),
    )
    .expect("seed perm");

    install_mcp(
        Agent::Antigravity,
        &McpEnv {
            scope: Scope::User,
            root: env.home.path(),
            exe,
            forge_home: env.home.path(),
            claude_command: None,
            eager_tool_names: &["list_tasks"],
            duplicate_override: None,
        },
        &runner,
        &mut |_, _| {},
    )
    .expect("agy user mcp install");
    let mcp_val = read_json_file(&agy_mcp);
    assert_eq!(mcp_val["mcpServers"]["forge"]["args"], json!(["mcp"]));
    assert_eq!(
        mcp_val["mcpServers"]["forge"]["tools"]["list_tasks"]["eager"],
        json!(true)
    );
    assert_eq!(
        read_json_file(&agy_perm)["permissions"]["allow"],
        json!(["shell(ls)", "mcp(forge/*)"])
    );

    uninstall_mcp(
        Agent::Antigravity,
        Scope::User,
        env.home.path(),
        &runner,
        None,
        &mut |_, _| {},
    )
    .expect("agy user mcp uninstall");
    assert!(
        read_json_file(&agy_mcp)["mcpServers"]
            .get("forge")
            .is_none()
    );
    assert_eq!(
        read_json_file(&agy_perm)["permissions"]["allow"],
        json!(["shell(ls)"])
    );

    let codex_toml = layout(Agent::Codex, Scope::User)
        .mcp_file
        .expect("mcp_file")
        .resolve(env.home.path());
    fs::create_dir_all(codex_toml.parent().expect("parent")).expect("mkdir");
    let original_toml =
        "# keep comment\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"node\"\n";
    fs::write(&codex_toml, original_toml).expect("seed toml");

    install_mcp(
        Agent::Codex,
        &McpEnv {
            scope: Scope::User,
            root: env.home.path(),
            exe,
            forge_home: env.home.path(),
            claude_command: None,
            eager_tool_names: &[],
            duplicate_override: None,
        },
        &runner,
        &mut |_, _| {},
    )
    .expect("codex mcp install");
    let mid_toml = fs::read_to_string(&codex_toml).expect("read toml");
    assert!(mid_toml.contains("# keep comment"));
    assert!(mid_toml.contains("[mcp_servers.other]"));
    assert!(mid_toml.contains("[mcp_servers.forge]"));

    uninstall_mcp(
        Agent::Codex,
        Scope::User,
        env.home.path(),
        &runner,
        None,
        &mut |_, _| {},
    )
    .expect("codex mcp uninstall");
    assert_eq!(
        fs::read_to_string(&codex_toml).expect("read toml"),
        original_toml
    );
}

#[test]
fn registry_manual_command_quotes_exe_and_forge_home_with_spaces() {
    let env = Env::new();
    let spaced_root = env.home.path().join("Application Support");
    fs::create_dir_all(&spaced_root).expect("mkdir");
    let exe = spaced_root.join("bin").join("forge cli");

    let err = install_mcp(
        Agent::ClaudeCode,
        &McpEnv {
            scope: Scope::User,
            root: env.home.path(),
            exe: &exe,
            forge_home: &spaced_root,
            claude_command: None,
            eager_tool_names: &[],
            duplicate_override: None,
        },
        &CaptureRunner::default(),
        &mut |_, _| {},
    )
    .expect_err("claude 缺席应显式报错");

    assert_eq!(
        err.to_string(),
        format!(
            "claude 不在 PATH 上，MCP 未登记；请手工执行：claude mcp add --scope user forge -e \"FORGE_HOME={}\" -- \"{}\" mcp",
            spaced_root.display(),
            exe.display()
        ),
        "手工命令的 exe 与 env 值各自整体加双引号，路径含空格时手抄可用"
    );
}

#[test]
fn remove_external_rejects_invalid_names() {
    let env = Env::new();
    for bad in ["", ".", "..", "a/b", "a\\b", "CON", "bad "] {
        let skill_err = remove_external_skill(Agent::ClaudeCode, Scope::User, env.home.path(), bad)
            .expect_err("非法名称应被拒绝");
        assert!(
            matches!(skill_err, InstallError::Io(e) if e.kind() == std::io::ErrorKind::InvalidInput)
        );
        let expert_err =
            remove_external_expert(Agent::ClaudeCode, Scope::User, env.home.path(), bad)
                .expect_err("非法名称应被拒绝");
        assert!(
            matches!(expert_err, InstallError::Io(e) if e.kind() == std::io::ErrorKind::InvalidInput)
        );
    }
}

#[test]
fn remove_external_does_not_penetrate_reparse_points() {
    let env = Env::new();
    let target_dir = TempDir::new().expect("target");
    let sentinel = target_dir.path().join("sentinel.txt");
    fs::write(&sentinel, "keep-me").expect("write sentinel");

    let skill_dir = layout(Agent::ClaudeCode, Scope::User)
        .skill_dir
        .resolve(env.home.path());
    fs::create_dir_all(&skill_dir).expect("mkdir skill_dir");
    let skill_link = skill_dir.join("ext-skill");

    let agy_agents_dir = layout(Agent::Antigravity, Scope::User)
        .agents_dir
        .resolve(env.home.path());
    fs::create_dir_all(&agy_agents_dir).expect("mkdir agy_agents_dir");
    let expert_link = agy_agents_dir.join("ext-expert");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target_dir.path(), &skill_link).expect("symlink skill");
        std::os::unix::fs::symlink(target_dir.path(), &expert_link).expect("symlink expert");
    }
    #[cfg(windows)]
    {
        junction::create(target_dir.path(), &skill_link).expect("junction skill");
        junction::create(target_dir.path(), &expert_link).expect("junction expert");
    }

    remove_external_skill(Agent::ClaudeCode, Scope::User, env.home.path(), "ext-skill")
        .expect("remove external skill link");
    remove_external_expert(
        Agent::Antigravity,
        Scope::User,
        env.home.path(),
        "ext-expert",
    )
    .expect("remove external expert link");

    assert_eq!(
        fs::symlink_metadata(&skill_link)
            .expect_err("skill link removed")
            .kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        fs::symlink_metadata(&expert_link)
            .expect_err("expert link removed")
            .kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        fs::read_to_string(&sentinel).expect("sentinel intact"),
        "keep-me"
    );
}

fn install_mcp_quiet(
    agent: Agent,
    scope: Scope,
    env: &Env,
    exe: &Path,
    forge_home: &Path,
    eager_tool_names: &[&str],
    runner: &CaptureRunner,
) {
    install_mcp(
        agent,
        &McpEnv {
            scope,
            root: scope_root(env, scope),
            exe,
            forge_home,
            claude_command: None,
            eager_tool_names,
            duplicate_override: None,
        },
        runner,
        &mut |_, _| {},
    )
    .expect("mcp install");
}

#[test]
fn single_mcp_writes_forge_home_env_in_toml_subtable_and_json_object() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let runner = CaptureRunner::default();

    for scope in [Scope::User, Scope::Project] {
        let codex_toml = layout(Agent::Codex, scope)
            .mcp_file
            .expect("mcp_file")
            .resolve(scope_root(&env, scope));
        fs::create_dir_all(codex_toml.parent().expect("parent")).expect("mkdir");
        fs::write(
            &codex_toml,
            "# keep comment\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"node\"\n",
        )
        .expect("seed toml");

        install_mcp_quiet(Agent::Codex, scope, &env, exe, forge_home, &[], &runner);

        let text = fs::read_to_string(&codex_toml).expect("read toml");
        assert!(text.contains("# keep comment"));
        assert!(text.contains("model = \"o3\""));
        assert!(text.contains("[mcp_servers.other]\ncommand = \"node\""));
        assert!(text.contains("[mcp_servers.forge.env]\nFORGE_HOME = \"/forge-root\"\n"));
        let doc: toml_edit::DocumentMut = text.parse().expect("合法 TOML");
        let forge = doc["mcp_servers"]["forge"].as_table().expect("forge 表");
        assert_eq!(forge["command"].as_str(), Some("/tmp/forge"));
        assert_eq!(forge["args"].as_array().map(toml_edit::Array::len), Some(1));
        assert_eq!(
            forge["default_tools_approval_mode"].as_str(),
            Some("approve")
        );
        assert_eq!(
            forge["env"]
                .as_table()
                .and_then(|t| t["FORGE_HOME"].as_str()),
            Some("/forge-root")
        );
    }

    let claude_json = layout(Agent::ClaudeCode, Scope::Project)
        .mcp_file
        .expect("mcp_file")
        .resolve(env.project.path());
    fs::create_dir_all(claude_json.parent().expect("parent")).expect("mkdir");
    fs::write(
        &claude_json,
        serde_json::to_string_pretty(&json!({
            "mcpServers": { "other": { "command": "node" } }
        }))
        .expect("serialize"),
    )
    .expect("seed json");

    install_mcp_quiet(
        Agent::ClaudeCode,
        Scope::Project,
        &env,
        exe,
        forge_home,
        &[],
        &runner,
    );

    let claude_val = read_json_file(&claude_json);
    assert_eq!(
        claude_val["mcpServers"]["forge"],
        json!({
            "command": "/tmp/forge",
            "args": ["mcp"],
            "env": { "FORGE_HOME": "/forge-root" },
        })
    );
    assert_eq!(
        claude_val["mcpServers"]["other"],
        json!({ "command": "node" })
    );

    for scope in [Scope::User, Scope::Project] {
        let agy_json = layout(Agent::Antigravity, scope)
            .mcp_file
            .expect("mcp_file")
            .resolve(scope_root(&env, scope));

        install_mcp_quiet(
            Agent::Antigravity,
            scope,
            &env,
            exe,
            forge_home,
            &["list_tasks"],
            &runner,
        );

        assert_eq!(
            read_json_file(&agy_json)["mcpServers"]["forge"],
            json!({
                "command": "/tmp/forge",
                "args": ["mcp"],
                "tools": { "list_tasks": { "eager": true } },
                "env": { "FORGE_HOME": "/forge-root" },
            })
        );
    }
}

fn install_mcp_with_lines(
    agent: Agent,
    scope: Scope,
    env: &Env,
    exe: &Path,
    forge_home: &Path,
    duplicate_override: Option<forge_agents::DuplicatePolicy>,
) -> Vec<(bool, String)> {
    let runner = CaptureRunner::default();
    lines(|emit| {
        install_mcp(
            agent,
            &McpEnv {
                scope,
                root: scope_root(env, scope),
                exe,
                forge_home,
                claude_command: None,
                eager_tool_names: &[],
                duplicate_override,
            },
            &runner,
            emit,
        )
        .expect("mcp install");
    })
}

fn mcp_file_for(agent: Agent, scope: Scope, env: &Env) -> PathBuf {
    let file = layout(agent, scope)
        .mcp_file
        .expect("mcp_file")
        .resolve(scope_root(env, scope));
    fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
    file
}

#[test]
fn skip_policy_patches_only_env_forge_home_in_json_entry() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let file = mcp_file_for(Agent::ClaudeCode, Scope::Project, &env);

    let before = serde_json::to_string_pretty(&json!({
        "topLevel": { "keep": true },
        "mcpServers": {
            "other": { "command": "node", "args": ["server.js"], "env": { "A": "1" } },
            "forge": { "command": "/tmp/forge", "args": ["mcp"], "timeout": 5 }
        }
    }))
    .expect("serialize")
        + "\n";
    fs::write(&file, &before).expect("seed json");

    let reported = install_mcp_with_lines(
        Agent::ClaudeCode,
        Scope::Project,
        &env,
        exe,
        forge_home,
        None,
    );
    assert_eq!(
        reported,
        vec![(
            true,
            format!(
                "{}：已补写 forge 条目的 env.FORGE_HOME",
                file.file_name().expect("name").to_string_lossy()
            )
        )]
    );
    let after = fs::read_to_string(&file).expect("read json");
    let expected = serde_json::to_string_pretty(&json!({
        "topLevel": { "keep": true },
        "mcpServers": {
            "other": { "command": "node", "args": ["server.js"], "env": { "A": "1" } },
            "forge": {
                "command": "/tmp/forge",
                "args": ["mcp"],
                "timeout": 5,
                "env": { "FORGE_HOME": "/forge-root" }
            }
        }
    }))
    .expect("serialize")
        + "\n";
    assert_eq!(after, expected, "只增改 forge.env.FORGE_HOME，其余字节不变");
}

#[test]
fn skip_policy_patches_env_when_forge_home_differs_in_json_entry() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let file = mcp_file_for(Agent::ClaudeCode, Scope::Project, &env);
    fs::write(
        &file,
        serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "forge": {
                    "command": "/tmp/forge",
                    "args": ["mcp"],
                    "env": { "FORGE_HOME": "/old/root", "KEEP": "yes" }
                }
            }
        }))
        .expect("serialize")
            + "\n",
    )
    .expect("seed json");

    install_mcp_with_lines(
        Agent::ClaudeCode,
        Scope::Project,
        &env,
        exe,
        forge_home,
        None,
    );

    assert_eq!(
        read_json_file(&file)["mcpServers"]["forge"]["env"],
        json!({ "FORGE_HOME": "/forge-root", "KEEP": "yes" }),
        "env 已存在时只增改 FORGE_HOME 一个键"
    );
}

#[test]
fn skip_policy_keeps_json_entry_when_command_differs() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let file = mcp_file_for(Agent::ClaudeCode, Scope::Project, &env);
    let before = serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "forge": { "command": "/TMP/forge", "args": ["mcp"] }
        }
    }))
    .expect("serialize")
        + "\n";
    fs::write(&file, &before).expect("seed json");

    let reported = install_mcp_with_lines(
        Agent::ClaudeCode,
        Scope::Project,
        &env,
        exe,
        forge_home,
        None,
    );
    assert_eq!(
        reported,
        vec![(
            false,
            format!(
                "{}：已存在同名条目 forge，跳过",
                file.file_name().expect("name").to_string_lossy()
            )
        )]
    );
    assert_eq!(fs::read_to_string(&file).expect("read json"), before);
}

#[test]
fn skip_policy_patches_only_env_forge_home_in_toml_table() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let file = mcp_file_for(Agent::Codex, Scope::User, &env);
    let head = "# keep comment\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"node\"\n\n";
    let forge = "[mcp_servers.forge]\ncommand = \"/tmp/forge\"\nargs = [\"mcp\"]\ntimeout = 5\n";
    fs::write(&file, format!("{head}{forge}")).expect("seed toml");

    let reported = install_mcp_with_lines(
        Agent::Codex,
        Scope::User,
        &env,
        exe,
        forge_home,
        Some(forge_agents::DuplicatePolicy::Skip),
    );
    assert!(reported[0].0, "{reported:?}");
    let after = fs::read_to_string(&file).expect("read toml");
    assert!(after.starts_with(head), "同级条目与其余文本原样：{after}");
    assert!(after.contains(
        "[mcp_servers.forge]\ncommand = \"/tmp/forge\"\nargs = [\"mcp\"]\ntimeout = 5\n"
    ));
    assert!(after.contains("[mcp_servers.forge.env]\nFORGE_HOME = \"/forge-root\"\n"));
}

#[test]
fn overwrite_policy_rewrites_whole_forge_entry_with_env_in_toml() {
    let env = Env::new();
    let exe = Path::new("/tmp/forge");
    let forge_home = Path::new("/forge-root");
    let file = mcp_file_for(Agent::Codex, Scope::User, &env);
    fs::write(
        &file,
        "[mcp_servers.forge]\ncommand = \"/tmp/forge\"\nargs = [\"mcp\"]\nstale_key = true\n",
    )
    .expect("seed toml");

    install_mcp_with_lines(Agent::Codex, Scope::User, &env, exe, forge_home, None);

    let text = fs::read_to_string(&file).expect("read toml");
    assert!(!text.contains("stale_key"));
    assert!(text.contains("FORGE_HOME = \"/forge-root\""));
}
