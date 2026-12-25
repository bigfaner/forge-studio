//! 项目键契约测试：路径样本集表驱动，期望键按参照算法生成后固化于 fixture。

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use forge_infra::ports::{Canonicalize, CommandRunner, RunError, RunOutput};
use forge_infra::project_key::{
    KeyError, ProjectKeyDeps, derive_dir_name, flatten_workspace_path, hash8_of_path,
    is_in_worktree_marker, normalize_dir_spelling, parse_worktree_porcelain, resolve_project_key,
};

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/");

struct SampleRow {
    kind: String,
    sample: String,
    canonical: String,
    expected: String,
}

fn load_samples() -> Result<Vec<SampleRow>, io::Error> {
    let text = fs::read_to_string(format!("{FIXTURE_DIR}project-key-samples.txt"))?;
    let rows = text
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .map(|line| {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            assert_eq!(parts.len(), 4, "fixture 行格式错误：{line}");
            SampleRow {
                kind: parts[0].to_owned(),
                sample: parts[1].to_owned(),
                canonical: parts[2].to_owned(),
                expected: parts[3].to_owned(),
            }
        })
        .collect();
    Ok(rows)
}

struct FakeCanonicalize {
    map: BTreeMap<String, PathBuf>,
}

impl Canonicalize for FakeCanonicalize {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
        self.map
            .get(path.to_string_lossy().as_ref())
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "样本表外的路径不可达"))
    }
}

struct FakeRunner {
    stdout: String,
    fail: bool,
    calls: Mutex<usize>,
}

impl CommandRunner for FakeRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        if let Ok(mut guard) = self.calls.lock() {
            *guard += 1;
        }
        if self.fail {
            return Err(RunError {
                message: "git 缺席".to_owned(),
                timed_out: false,
            });
        }
        Ok(RunOutput {
            stdout: self.stdout.clone(),
            stderr: String::new(),
            code: 0,
        })
    }
}

fn lock_count(counter: &Mutex<usize>) -> usize {
    match counter.lock() {
        Ok(guard) => *guard,
        Err(_) => 0,
    }
}

fn build_canonicalize(rows: &[&SampleRow]) -> FakeCanonicalize {
    let mut map = BTreeMap::new();
    for row in rows {
        if row.kind == "worktree" {
            map.insert(row.sample.clone(), PathBuf::from(&row.sample));
        } else {
            map.insert(row.sample.clone(), PathBuf::from(&row.canonical));
        }
        map.insert(row.canonical.clone(), PathBuf::from(&row.canonical));
    }
    FakeCanonicalize { map }
}

fn no_op_runner() -> FakeRunner {
    FakeRunner {
        stdout: String::new(),
        fail: false,
        calls: Mutex::new(0),
    }
}

#[test]
fn frozen_samples_match_reference_algorithm() -> Result<(), Box<dyn Error>> {
    let rows = load_samples()?;
    assert!(rows.len() >= 5, "样本集不应被裁剪");
    let porcelain = fs::read_to_string(format!("{FIXTURE_DIR}worktree-porcelain.txt"))?;
    for row in &rows {
        let canon = build_canonicalize(std::slice::from_ref(&row));
        let runner = FakeRunner {
            stdout: porcelain.clone(),
            fail: false,
            calls: Mutex::new(0),
        };
        let deps = ProjectKeyDeps {
            canonicalize: &canon,
            runner: &runner,
        };
        let resolution = resolve_project_key(Path::new(&row.sample), &deps)?;
        assert_eq!(
            resolution.key, row.expected,
            "样本 {} 的键与固化期望不一致",
            row.sample
        );
        match row.kind.as_str() {
            "main" => {
                assert!(!resolution.rolled_up);
                assert!(resolution.main_root.is_none());
                assert!(resolution.fallback_reason.is_none());
            }
            "worktree" => {
                assert!(resolution.rolled_up, "worktree 样本应归拢：{}", row.sample);
                assert_eq!(
                    resolution.main_root,
                    Some(PathBuf::from(&row.canonical)),
                    "主检出根应随拼写改写并规范化"
                );
                assert!(resolution.fallback_reason.is_none());
            }
            other => return Err(format!("未知样本形态 {other}").into()),
        }
    }
    Ok(())
}

#[test]
fn relative_path_rejected() -> Result<(), Box<dyn Error>> {
    let canon = FakeCanonicalize {
        map: BTreeMap::new(),
    };
    let runner = no_op_runner();
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    match resolve_project_key(Path::new("relative\\dir"), &deps) {
        Err(err) => {
            assert!(matches!(err, KeyError::RelativePath(_)));
            assert_eq!(err.code(), "ERR_PROJECT_PATH_UNRESOLVABLE");
            Ok(())
        }
        Ok(_) => Err("相对路径应被拒".into()),
    }
}

#[test]
fn unreachable_path_rejected() -> Result<(), Box<dyn Error>> {
    let canon = FakeCanonicalize {
        map: BTreeMap::new(),
    };
    let runner = no_op_runner();
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    match resolve_project_key(Path::new("Z:\\missing\\nope"), &deps) {
        Err(err) => {
            assert!(matches!(err, KeyError::Unreachable(_)));
            assert_eq!(err.code(), "ERR_PROJECT_PATH_UNRESOLVABLE");
            Ok(())
        }
        Ok(_) => Err("不可达路径应被拒".into()),
    }
}

#[test]
fn blank_path_rejected() -> Result<(), Box<dyn Error>> {
    let canon = FakeCanonicalize {
        map: BTreeMap::new(),
    };
    let runner = no_op_runner();
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    match resolve_project_key(Path::new("   "), &deps) {
        Err(err) => {
            assert!(matches!(err, KeyError::Derivation));
            assert_eq!(err.code(), "ERR_PROJECT_KEY_DERIVATION");
            Ok(())
        }
        Ok(_) => Err("空白路径应被拒".into()),
    }
}

#[test]
fn non_member_worktree_falls_back_to_cwd_key() -> Result<(), Box<dyn Error>> {
    let sample = r"Z:\project\dsh\forge-studio\.forge\worktrees\plugins";
    let stdout = fs::read_to_string(format!("{FIXTURE_DIR}worktree-porcelain-foreign.txt"))?;
    let canon = FakeCanonicalize {
        map: BTreeMap::from([(sample.to_owned(), PathBuf::from(sample))]),
    };
    let runner = FakeRunner {
        stdout,
        fail: false,
        calls: Mutex::new(0),
    };
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    let resolution = resolve_project_key(Path::new(sample), &deps)?;
    assert!(!resolution.rolled_up);
    assert_eq!(resolution.key, derive_dir_name(sample));
    assert!(
        resolution
            .fallback_reason
            .unwrap_or_default()
            .contains("清单不含")
    );
    Ok(())
}

#[test]
fn git_failure_falls_back_to_cwd_key() -> Result<(), Box<dyn Error>> {
    let sample = r"Z:\project\dsh\forge-studio\.forge\worktrees\plugins";
    let canon = FakeCanonicalize {
        map: BTreeMap::from([(sample.to_owned(), PathBuf::from(sample))]),
    };
    let runner = FakeRunner {
        stdout: String::new(),
        fail: true,
        calls: Mutex::new(0),
    };
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    let resolution = resolve_project_key(Path::new(sample), &deps)?;
    assert!(!resolution.rolled_up);
    assert_eq!(resolution.key, derive_dir_name(sample));
    assert!(
        resolution
            .fallback_reason
            .unwrap_or_default()
            .contains("fail-soft")
    );
    Ok(())
}

#[test]
fn marker_miss_skips_git_call() -> Result<(), Box<dyn Error>> {
    let sample = r"Z:\project\dsh\forge-studio\.forge\tmp";
    assert!(!is_in_worktree_marker(sample));
    let canon = FakeCanonicalize {
        map: BTreeMap::from([(sample.to_owned(), PathBuf::from(sample))]),
    };
    let runner = no_op_runner();
    let deps = ProjectKeyDeps {
        canonicalize: &canon,
        runner: &runner,
    };
    let resolution = resolve_project_key(Path::new(sample), &deps)?;
    assert_eq!(lock_count(&runner.calls), 0, "标记不命中不得调 git");
    assert_eq!(resolution.key, derive_dir_name(sample));
    Ok(())
}

#[test]
fn porcelain_parsing_keeps_main_checkout_first() {
    let output = [
        "worktree Z:/main/repo",
        "HEAD abc",
        "branch refs/heads/main",
        "",
        "worktree Z:/main/repo/.forge/worktrees/wt-a",
        "HEAD abc",
        "detached",
        "",
    ]
    .join("\n");
    let entries = parse_worktree_porcelain(&output);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "Z:/main/repo");
    assert_eq!(entries[0].branch.as_deref(), Some("refs/heads/main"));
    assert_eq!(entries[1].path, "Z:/main/repo/.forge/worktrees/wt-a");
    assert!(entries[1].branch.is_none());
}

#[test]
fn derivation_helpers_match_reference() {
    assert_eq!(hash8_of_path(r"Z:\project\dsh\forge-studio"), "02e715a6");
    assert_eq!(
        flatten_workspace_path(r"Z:\project\dsh\forge-studio"),
        "Z-project-dsh-forge-studio"
    );
    assert_eq!(
        derive_dir_name(r"Z:\project\dsh\forge-studio"),
        "Z-project-dsh-forge-studio@02e715a6"
    );
    assert_eq!(
        flatten_workspace_path("/home/user/demo"),
        "-home-user-demo",
        "POSIX 前导收敛为前导 -"
    );
    assert_eq!(
        flatten_workspace_path(r"\\server\share\repo"),
        "--server-share-repo",
        "UNC 双前导收敛为前导 -"
    );
}

#[test]
fn posix_form_input_normalizes_slashes_cross_platform() {
    assert_eq!(
        normalize_dir_spelling("/home/user/demo"),
        r"\home\user\demo",
        "非 Windows 形态输入同样归一为反斜杠——键算法跨平台一致"
    );
    assert_eq!(
        hash8_of_path("/home/user/demo"),
        hash8_of_path(r"\home\user\demo")
    );
}
