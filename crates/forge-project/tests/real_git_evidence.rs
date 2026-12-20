//! 真机 git 反查取证：对本仓 HEAD~1 建临时 worktree，跑真 git 双径反查。
//! 仅人手工点名运行（同 1.1 real-db 口径），不进 CI 门禁。

use forge_infra::ports::CommandRunner;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct WorktreeGuard(PathBuf, PathBuf);

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.to_str() {
            let runner = forge_infra::ports::SystemRunner;
            let _ = runner.run(
                "git",
                &["worktree", "remove", "--force", path],
                Some(&self.1),
            );
        }
    }
}

#[test]
#[ignore = "真机 git 反查取证，仅人手工点名运行"]
fn real_git_reverse_lookup_on_temp_worktree() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repo root")
        .to_path_buf();
    let runner = forge_infra::ports::SystemRunner;
    let target = runner
        .run("git", &["rev-parse", "HEAD~1"], Some(&repo_root))
        .expect("rev-parse HEAD~1")
        .stdout
        .trim()
        .to_owned();
    assert_eq!(
        target.len(),
        40,
        "临时 worktree 锚定 HEAD~1，与主检出 HEAD 区分"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let worktree_path = tmp.path().join("probe-wt");
    runner
        .run(
            "git",
            &[
                "worktree",
                "add",
                "-b",
                "probe-wt",
                worktree_path.to_str().expect("utf8 path"),
                &target,
            ],
            Some(&repo_root),
        )
        .expect("worktree add");
    let _guard = WorktreeGuard(worktree_path.clone(), repo_root.clone());

    let traces: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&traces);
    let evidence = forge_project::git::resolve_fix_evidence(
        &runner,
        Some(&repo_root),
        &target,
        &move |message| sink.lock().expect("trace lock").push(message.to_owned()),
    );

    println!("real evidence: {evidence:?}");
    println!("real traces: {:?}", traces.lock().expect("trace lock"));

    let expected = worktree_path.canonicalize().expect("canonical worktree");
    let actual = std::path::Path::new(evidence.worktree.as_deref().expect("worktree hit"))
        .canonicalize()
        .expect("canonical evidence path");
    assert_eq!(
        actual, expected,
        "porcelain 命中 HEAD==hash 的临时 worktree"
    );
    assert_eq!(evidence.branch.as_deref(), Some("probe-wt"));
}
