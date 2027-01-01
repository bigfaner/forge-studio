mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        Claude,
        Antigravity,
        Codex,
        Pi,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Scope {
        #[default]
        User,
        Project,
    }

    impl std::fmt::Display for Scope {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Scope::User => write!(f, "user"),
                Scope::Project => write!(f, "project"),
            }
        }
    }

    pub(crate) mod args {
        pub(crate) use super::{AgentArg, Scope};
    }

    #[derive(Debug)]
    pub(crate) struct InstallArgs {
        pub(crate) agent: AgentArg,
        pub(crate) scope: Scope,
        pub(crate) uninstall: bool,
    }

    #[cfg(test)]
    fn dispatch(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        now_utc: chrono::DateTime<chrono::Utc>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        let agent = match args.agent {
            AgentArg::Claude => forge_agents::Agent::ClaudeCode,
            AgentArg::Antigravity => forge_agents::Agent::Antigravity,
            AgentArg::Codex => forge_agents::Agent::Codex,
            AgentArg::Pi => forge_agents::Agent::Pi,
        };
        let scope = match args.scope {
            Scope::User => forge_agents::Scope::User,
            Scope::Project => forge_agents::Scope::Project,
        };
        let exe = std::env::current_exe().map_err(InstallError::Io)?;
        let request = InstallRequest {
            scope,
            uninstall: args.uninstall,
            forge_home: home_root,
            home_root,
            project_root,
            exe: &exe,
            runner,
            claude_command,
            now_utc,
            eager_tool_names: &forge_mcp::tools::TOOL_NAMES,
            duplicate_override: None,
            custom_skills: &[],
            custom_experts: &[],
        };
        forge_agents::install::run(agent, &request, emit)
    }

    #[cfg(test)]
    pub(crate) fn run_with_reporter_at(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        now_utc: chrono::DateTime<chrono::Utc>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        dispatch(
            args,
            home_root,
            project_root,
            runner,
            claude_command,
            now_utc,
            emit,
        )
    }
}

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, TimeZone, Utc};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs,
    args::{AgentArg, Scope},
};

use forge_agents::{Agent, SKILLS};

struct RejectAnyCallRunner {
    calls: AtomicUsize,
}

impl RejectAnyCallRunner {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }
}

impl CommandRunner for RejectAnyCallRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        unreachable!("项目级技能安装测试不应调用外部命令，实际收到：{program} {args:?}");
    }
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn fixed_utc() -> DateTime<Utc> {
    must(
        Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
            .single()
            .ok_or("invalid timestamp"),
    )
}

fn arg_of(agent: Agent) -> AgentArg {
    match agent {
        Agent::ClaudeCode => AgentArg::Claude,
        Agent::Antigravity => AgentArg::Antigravity,
        Agent::Codex => AgentArg::Codex,
        Agent::Pi => AgentArg::Pi,
        Agent::OpenCode => unreachable!("opencode CLI 参数暂未接入"),
    }
}

fn project_args(agent: Agent) -> InstallArgs {
    InstallArgs {
        agent: arg_of(agent),
        scope: Scope::Project,
        uninstall: false,
    }
}

fn run_at(
    args: &InstallArgs,
    home: &Path,
    project: &Path,
    now_utc: DateTime<Utc>,
) -> Result<Vec<(bool, String)>, install::InstallError> {
    let runner = RejectAnyCallRunner::new();
    let mut lines = Vec::new();
    let res = install::run_with_reporter_at(
        args,
        home,
        project,
        &runner,
        None,
        now_utc,
        &mut |stdout, line| {
            lines.push((stdout, line.to_string()));
        },
    );
    res.map(|()| lines)
}

fn skill_dir_for(project: &Path, agent: Agent) -> PathBuf {
    match agent {
        Agent::ClaudeCode => project.join(".claude").join("skills"),
        Agent::Antigravity | Agent::Codex => project.join(".agents").join("skills"),
        Agent::Pi => project.join(".pi").join("skills"),
        Agent::OpenCode => project.join(".opencode").join("skills"),
    }
}

#[test]
fn project_install_backs_up_differing_tree_for_all_three_hosts_and_prints_path() {
    let now = fixed_utc();
    for agent in [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex] {
        let home = must(tempdir());
        let project = must(tempdir());
        let grilling_dir = skill_dir_for(project.path(), agent).join("grilling");
        must(fs::create_dir_all(grilling_dir.join("extra")));
        must(fs::write(grilling_dir.join("SKILL.md"), "stale skill\n"));
        must(fs::write(
            grilling_dir.join("extra").join("stale.txt"),
            "stale extra\n",
        ));

        let lines = must(run_at(
            &project_args(agent),
            home.path(),
            project.path(),
            now,
        ));

        let expected_backup = project
            .path()
            .join(".forge")
            .join("backup")
            .join(agent.definition().identity.cli_name)
            .join("2026-12-15T10-30-45Z");
        let backed_up_grilling = expected_backup.join("skills").join("grilling");
        assert_eq!(
            must(fs::read_to_string(backed_up_grilling.join("SKILL.md"))),
            "stale skill\n"
        );
        let mut backup_entries: Vec<String> = must(fs::read_dir(&backed_up_grilling))
            .filter_map(|entry| must(entry).file_name().into_string().ok())
            .collect();
        backup_entries.sort();
        assert_eq!(
            backup_entries,
            vec!["SKILL.md".to_string()],
            "备份只应含托管文件，不应搬走非托管文件"
        );
        assert_eq!(
            must(fs::read_to_string(
                grilling_dir.join("extra").join("stale.txt")
            )),
            "stale extra\n",
            "非托管文件应原位保留"
        );
        assert_ne!(
            must(fs::read_to_string(grilling_dir.join("SKILL.md"))),
            "stale skill\n"
        );

        let expected_backup_str = expected_backup.display().to_string();
        assert!(
            lines
                .iter()
                .any(|(stdout, line)| *stdout && line.contains(&expected_backup_str)),
            "stdout 应打印备份目录路径 {expected_backup_str}，实际：{lines:?}"
        );
    }
}

#[test]
fn cross_host_codex_to_agy_and_back_leaves_zero_residue() {
    let home = must(tempdir());
    let project = must(tempdir());
    let now = fixed_utc();

    must(run_at(
        &project_args(Agent::Codex),
        home.path(),
        project.path(),
        now,
    ));
    let grilling_dir = skill_dir_for(project.path(), Agent::Codex).join("grilling");
    let openai_yaml = grilling_dir.join("agents").join("openai.yaml");
    assert!(openai_yaml.is_file());

    let agy_lines = must(run_at(
        &project_args(Agent::Antigravity),
        home.path(),
        project.path(),
        now,
    ));
    assert!(
        !openai_yaml.exists(),
        "从 codex 切到 agy 后目标目录不应残留 agents/openai.yaml"
    );
    assert!(!grilling_dir.join("agents").exists());

    let agy_backup = project
        .path()
        .join(".forge")
        .join("backup")
        .join("agy")
        .join("2026-12-15T10-30-45Z");
    assert!(
        agy_backup
            .join("skills")
            .join("grilling")
            .join("agents")
            .join("openai.yaml")
            .is_file()
    );
    let agy_backup_str = agy_backup.display().to_string();
    assert!(
        agy_lines
            .iter()
            .any(|(stdout, line)| *stdout && line.contains(&agy_backup_str))
    );

    must(run_at(
        &project_args(Agent::Codex),
        home.path(),
        project.path(),
        now,
    ));
    assert!(openai_yaml.is_file());
    assert!(
        project
            .path()
            .join(".forge")
            .join("backup")
            .join("codex")
            .join("2026-12-15T10-30-45Z")
            .join("skills")
            .join("grilling")
            .join("SKILL.md")
            .is_file()
    );
}

#[test]
fn identical_skill_tree_skips_backup_creation() {
    let now = fixed_utc();
    for agent in [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex] {
        let home = must(tempdir());
        let project = must(tempdir());

        must(run_at(
            &project_args(agent),
            home.path(),
            project.path(),
            now,
        ));
        assert!(!project.path().join(".forge").join("backup").exists());

        let lines = must(run_at(
            &project_args(agent),
            home.path(),
            project.path(),
            now,
        ));
        assert!(
            !project.path().join(".forge").join("backup").exists(),
            "内容完全一致时不应创建 .forge/backup"
        );
        assert!(
            !lines
                .iter()
                .any(|(_, line)| line.contains(".forge") && line.contains("backup"))
        );
    }
}

#[test]
fn backup_failure_aborts_fail_closed_and_preserves_old_skill_dir() {
    let home = must(tempdir());
    let project = must(tempdir());
    let now = fixed_utc();

    must(run_at(
        &project_args(Agent::Codex),
        home.path(),
        project.path(),
        now,
    ));

    let grilling_dir = skill_dir_for(project.path(), Agent::Codex).join("grilling");
    let sentinel_skill = must(fs::read(grilling_dir.join("SKILL.md")));
    let sentinel_yaml = must(fs::read(grilling_dir.join("agents").join("openai.yaml")));

    let forge_dir = project.path().join(".forge");
    must(fs::create_dir_all(&forge_dir));
    must(fs::write(forge_dir.join("backup"), b"blocking-file"));

    let res = run_at(
        &project_args(Agent::Antigravity),
        home.path(),
        project.path(),
        now,
    );
    let err = res.expect_err("备份目录不可创建时必须报错中止");
    let install::InstallError::Io(io_err) = err else {
        unreachable!("预期为 IO 错误，实际收到：{err:?}");
    };
    assert!(
        matches!(
            io_err.kind(),
            std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::NotADirectory
        ),
        "预期为 AlreadyExists 或 NotADirectory，实际收到：{io_err:?}"
    );

    assert_eq!(
        must(fs::read(grilling_dir.join("SKILL.md"))),
        sentinel_skill
    );
    assert_eq!(
        must(fs::read(grilling_dir.join("agents").join("openai.yaml"))),
        sentinel_yaml
    );
}

#[test]
fn multiple_skills_share_batch_dir_and_same_second_collision_appends_suffix() {
    let home = must(tempdir());
    let project = must(tempdir());
    let now = fixed_utc();

    must(run_at(
        &project_args(Agent::Codex),
        home.path(),
        project.path(),
        now,
    ));

    let skill_root = skill_dir_for(project.path(), Agent::Antigravity);
    for (name, _) in SKILLS {
        must(fs::write(
            skill_root.join(name).join("SKILL.md"),
            format!("stale-{name}\n"),
        ));
    }

    let first_lines = must(run_at(
        &project_args(Agent::Antigravity),
        home.path(),
        project.path(),
        now,
    ));
    let batch1 = project
        .path()
        .join(".forge")
        .join("backup")
        .join("agy")
        .join("2026-12-15T10-30-45Z");
    for (name, _) in SKILLS {
        assert_eq!(
            must(fs::read_to_string(
                batch1.join("skills").join(name).join("SKILL.md")
            )),
            format!("stale-{name}\n"),
            "同批多个技能应共用同一时间戳目录：{name}"
        );
    }
    let batch1_name = must(batch1.file_name().ok_or("missing name")).to_string_lossy();
    assert!(!batch1_name.contains(':'));
    assert!(
        first_lines
            .iter()
            .any(|(stdout, line)| *stdout && line.contains(&batch1.display().to_string()))
    );

    must(fs::write(
        skill_root.join("grilling").join("SKILL.md"),
        "modified-1\n",
    ));
    let second_lines = must(run_at(
        &project_args(Agent::Antigravity),
        home.path(),
        project.path(),
        now,
    ));
    let batch2 = project
        .path()
        .join(".forge")
        .join("backup")
        .join("agy")
        .join("2026-12-15T10-30-45Z-1");
    assert_eq!(
        must(fs::read_to_string(
            batch2.join("skills").join("grilling").join("SKILL.md")
        )),
        "modified-1\n"
    );
    assert!(
        second_lines
            .iter()
            .any(|(stdout, line)| *stdout && line.contains(&batch2.display().to_string()))
    );

    must(fs::write(
        skill_root.join("grilling").join("SKILL.md"),
        "modified-2\n",
    ));
    must(run_at(
        &project_args(Agent::Antigravity),
        home.path(),
        project.path(),
        now,
    ));
    let batch3 = project
        .path()
        .join(".forge")
        .join("backup")
        .join("agy")
        .join("2026-12-15T10-30-45Z-2");
    assert_eq!(
        must(fs::read_to_string(
            batch3.join("skills").join("grilling").join("SKILL.md")
        )),
        "modified-2\n"
    );
}

#[test]
fn user_scope_never_creates_project_backup() {
    let home = must(tempdir());
    let project = must(tempdir());
    let now = fixed_utc();

    let user_args = InstallArgs {
        agent: AgentArg::Codex,
        scope: Scope::User,
        uninstall: false,
    };
    must(run_at(&user_args, home.path(), project.path(), now));
    must(fs::write(
        home.path()
            .join(".codex")
            .join("skills")
            .join("grilling")
            .join("SKILL.md"),
        "modified-user\n",
    ));
    must(run_at(&user_args, home.path(), project.path(), now));

    assert!(!project.path().join(".forge").join("backup").exists());
    assert!(!home.path().join(".forge").join("backup").exists());
}
