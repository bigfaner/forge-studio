#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试夹具：panic 即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};

use forge_agents::{
    CapabilitiesRoot, CapabilityKind, CommandRunner, ImportRequest, ImportSource, TempRoot, import,
};
use forge_infra::ports::{RunError, RunOutput};
use tempfile::tempdir;

const FIXTURE_ORIGIN: &str = "https://fixture.local";

/// 测试侧组合根：把夹具 origin 地址映射为本地路径后用 std::process 直接 spawn git，
/// 只操作临时目录内的本地仓库，全程零网络、不触生产缝。
struct LocalGitRunner {
    repos_root: PathBuf,
}

impl CommandRunner for LocalGitRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError> {
        let mapped: Vec<String> = args
            .iter()
            .map(|arg| {
                self.local_repo_path(arg)
                    .unwrap_or_else(|| (*arg).to_owned())
            })
            .collect();
        let refs: Vec<&str> = mapped.iter().map(String::as_str).collect();
        run_git(program, &refs, cwd)
    }
}

fn run_git(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError> {
    let mut command = std::process::Command::new(program);
    command.args(args);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let output = command.output().map_err(|e| RunError {
        message: format!("{program} 启动失败：{e}"),
        timed_out: false,
    })?;
    if !output.status.success() {
        return Err(RunError {
            message: format!(
                "{program} {args:?} 退出码非零：{}",
                String::from_utf8_lossy(&output.stderr)
            ),
            timed_out: false,
        });
    }
    Ok(RunOutput {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        code: output.status.code().unwrap_or(-1),
    })
}

impl LocalGitRunner {
    fn local_repo_path(&self, arg: &str) -> Option<String> {
        let rest = arg.strip_prefix(FIXTURE_ORIGIN)?;
        let repo = rest.strip_prefix('/')?.split(".git").next()?;
        Some(self.repos_root.join(repo).to_string_lossy().into_owned())
    }
}

struct FixedRoot(PathBuf);

impl TempRoot for FixedRoot {
    fn temp_root(&self) -> PathBuf {
        self.0.clone()
    }
}

struct FixedCapRoot(PathBuf);

impl CapabilitiesRoot for FixedCapRoot {
    fn capabilities_root(&self) -> Result<PathBuf, forge_agents::ImportError> {
        Ok(self.0.clone())
    }
}

struct Fixture {
    temp: tempfile::TempDir,
    repos_root: PathBuf,
    runner: LocalGitRunner,
    cap_root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempdir().expect("临时目录应可建");
        let repos_root = temp.path().join("repos");
        let cap_root = temp.path().join("home").join("capabilities");
        fs::create_dir_all(&repos_root).expect("repos 根应可建");
        fs::create_dir_all(&cap_root).expect("capabilities 根应可建");
        Self {
            runner: LocalGitRunner {
                repos_root: repos_root.clone(),
            },
            repos_root,
            cap_root,
            temp,
        }
    }

    fn repo(&self, name: &str, files: &[(&str, &str)]) {
        let repo_dir = self.repos_root.join(name);
        for (rel, body) in files {
            let path = repo_dir.join(rel);
            fs::create_dir_all(path.parent().expect("文件应有父目录")).expect("来源目录应可建");
            fs::write(&path, body).expect("夹具文件应可写");
        }
        git(&repo_dir, &["init"]);
        git(&repo_dir, &["add", "-A"]);
        git(
            &repo_dir,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@test",
                "commit",
                "-m",
                "init",
            ],
        );
    }

    fn import(
        &self,
        kind: CapabilityKind,
        url: &str,
    ) -> Result<forge_agents::ImportOutcome, forge_agents::ImportError> {
        let req = ImportRequest {
            kind,
            source: ImportSource::Url(url.to_owned()),
            target_name: None,
            overwrite: false,
            runner: &self.runner,
            bytes: &forge_agents::LocalFileFetcher,
            temp_root: &FixedRoot(self.temp.path().to_path_buf()),
            root: &FixedCapRoot(self.cap_root.clone()),
        };
        import(&req)
    }
}

fn git(dir: &Path, args: &[&str]) {
    run_git("git", args, Some(dir))
        .unwrap_or_else(|e| panic!("git {args:?} 应可执行：{}", e.message));
}

fn read_skill(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join("skills").join(name).join("SKILL.md"))
        .unwrap_or_else(|e| panic!("落盘 SKILL.md 应可读：{e}"))
}

#[test]
fn git_skill_repo_root_imports_whole_repo() {
    let fixture = Fixture::new();
    fixture.repo(
        "skill-repo",
        &[(
            "SKILL.md",
            "---\nname: skill-repo\ndescription: 描述\n---\n\n正文\n",
        )],
    );
    let url = format!("{FIXTURE_ORIGIN}/skill-repo.git");

    let outcome = fixture
        .import(CapabilityKind::Skill, &url)
        .expect("Git 技能仓库根导入应成功");
    assert_eq!(outcome.name, "skill-repo");
    assert_eq!(outcome.origin, url);
    assert_eq!(
        read_skill(&fixture.cap_root, "skill-repo"),
        "---\nname: skill-repo\ndescription: 描述\n---\n\n正文\n"
    );
}

#[test]
fn git_skill_subdir_imports_only_that_subdir() {
    let fixture = Fixture::new();
    fixture.repo(
        "skill-multi",
        &[
            (
                "skills/alpha/SKILL.md",
                "---\nname: alpha\ndescription: 描述\n---\n\n正文\n",
            ),
            (
                "skills/beta/SKILL.md",
                "---\nname: beta\ndescription: 描述\n---\n\n正文\n",
            ),
            ("docs/notes.md", "无关文件\n"),
        ],
    );

    let outcome = fixture
        .import(
            CapabilityKind::Skill,
            &format!("{FIXTURE_ORIGIN}/skill-multi.git/tree/main/skills/alpha"),
        )
        .expect("Git 技能子目录导入应成功");
    assert_eq!(outcome.name, "alpha");
    assert_eq!(
        read_skill(&fixture.cap_root, "alpha"),
        "---\nname: alpha\ndescription: 描述\n---\n\n正文\n"
    );
    assert!(
        !fixture.cap_root.join("skills").join("beta").exists(),
        "只应落盘子目录自身，不应带上同级条目"
    );
}

#[test]
fn git_expert_subdir_with_unique_markdown_imports() {
    let fixture = Fixture::new();
    fixture.repo(
        "expert-multi",
        &[(
            "experts/beta/beta.md",
            "---\nname: beta\ndescription: 描述\n---\n\n正文\n",
        )],
    );

    let outcome = fixture
        .import(
            CapabilityKind::Expert,
            &format!("{FIXTURE_ORIGIN}/expert-multi.git/tree/main/experts/beta"),
        )
        .expect("Git 专家子目录唯一 .md 导入应成功");
    assert_eq!(outcome.name, "beta");
    let landed = fixture.cap_root.join("experts").join("beta.md");
    assert!(landed.is_file(), "专家正本应在位");
}

#[test]
fn git_missing_subdir_fails_with_exact_code() {
    let fixture = Fixture::new();
    fixture.repo(
        "skill-multi",
        &[(
            "skills/alpha/SKILL.md",
            "---\nname: alpha\ndescription: 描述\n---\n\n正文\n",
        )],
    );

    let err = fixture
        .import(
            CapabilityKind::Skill,
            &format!("{FIXTURE_ORIGIN}/skill-multi.git/tree/main/skills/absent"),
        )
        .expect_err("不存在的子目录应失败");
    assert_eq!(err.code(), "ERR_IMPORT_SUBDIR_MISSING", "{err} 错误码");
    assert!(
        !fixture.cap_root.join("skills").join("absent").exists(),
        "失败不应落盘"
    );
}
