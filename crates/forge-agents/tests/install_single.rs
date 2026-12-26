//! forge_agents::install 单项入口的集成测试：tempdir 作用户目录与项目目录，
//! AssetEnv 注入作用域、两个根与时钟；只触技能与专家落点，不触 MCP、hooks、permissions、托管块。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use tempfile::TempDir;

use forge_agents::{
    Agent, EXPERTS, SKILLS, Scope, expert_file,
    install::{
        AssetEnv, ExpertRef, InstallRequest, SkillRef, install_expert, install_skill, run,
        uninstall_expert, uninstall_skill,
    },
    render_expert, render_skill_files, tree_digest,
};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};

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

    let forge_agents::install::InstallError::Io(e) = &err else {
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
        home_root: env.home.path(),
        project_root: env.project.path(),
        exe: &exe,
        runner: &FakeRunner,
        claude_command: None,
        now_utc: fixed_now(),
        eager_tool_names: &[],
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
