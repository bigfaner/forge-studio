#[cfg(test)]
mod worktree_cli_support;

#[cfg(test)]
mod harness {
    use std::path::Path;
    use std::process::Output;

    use super::worktree_cli_support::{TestSandbox, forge_command};

    pub(crate) fn parse_create_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value.as_object().expect("create --json must be an object");
        let keys: Vec<_> = object.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec!["created", "diagnostics", "path"],
            "create --json must have exactly path/created/diagnostics fields"
        );
        assert!(object["path"].is_string());
        assert!(object["created"].is_boolean());
        assert!(object["diagnostics"].is_array());
        value
    }

    pub(crate) fn create_json(sandbox: &TestSandbox, args: &[&str]) -> serde_json::Value {
        let mut full = vec!["worktree", "create"];
        full.extend_from_slice(args);
        full.push("--json");
        parse_create_json(&sandbox.forge(&full))
    }

    pub(crate) fn registered_worktrees(sandbox: &TestSandbox) -> Vec<serde_json::Value> {
        let stdout = sandbox.forge_stdout(&["worktree", "list", "--json"]);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("list JSON object");
        value["worktrees"]
            .as_array()
            .expect("worktrees array")
            .clone()
    }

    pub(crate) fn branch_at(sandbox: &TestSandbox, path: &Path) -> String {
        let wanted = path.to_string_lossy().replace('\\', "/");
        let entry = registered_worktrees(sandbox)
            .into_iter()
            .find(|entry| entry["path"].as_str() == Some(wanted.as_str()))
            .unwrap_or_else(|| panic!("worktree at {} not registered", path.display()));
        entry["branch"]
            .as_str()
            .expect("branch short name")
            .to_owned()
    }

    pub(crate) fn assert_default_root_path(sandbox: &TestSandbox, actual: &str, name: &str) {
        let expected = sandbox
            .root
            .join(".forge")
            .join("worktrees")
            .join(name)
            .to_string_lossy()
            .into_owned();
        assert_eq!(actual, expected);
    }

    pub(crate) fn assert_stdout_is_only_path_line(output: &Output, expected_path: &Path) {
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            stdout.lines().collect::<Vec<_>>(),
            vec![expected_path.to_string_lossy().as_ref()],
            "stdout must be exactly the worktree directory path line"
        );
    }

    pub(crate) fn forge_from(cwd: &Path, sandbox: &TestSandbox, args: &[&str]) -> Output {
        let mut cmd = forge_command(cwd, &sandbox.git_config_global);
        cmd.args(args);
        cmd.output().expect("forge-cli run")
    }
}

use harness::{
    assert_default_root_path, assert_stdout_is_only_path_line, branch_at, create_json, forge_from,
    parse_create_json,
};
use worktree_cli_support::TestSandbox;

#[test]
fn create_default_lands_in_project_root_worktrees_dir_with_name_branch() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let output = sandbox.forge(&["worktree", "create", "wt1"]);
    assert_eq!(output.status.code(), Some(0));
    let expected = sandbox.root.join(".forge").join("worktrees").join("wt1");
    assert_stdout_is_only_path_line(&output, &expected);
    assert!(
        String::from_utf8_lossy(&output.stderr).trim().is_empty(),
        "stderr must be empty without warnings"
    );
    assert!(expected.is_dir(), "worktree directory must exist");
    assert_eq!(branch_at(&sandbox, &expected), "wt1");
}

#[test]
fn create_branch_option_overrides_branch_name_only() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let stdout = sandbox.forge_stdout(&["worktree", "create", "wt2", "--branch", "hotfix/a"]);
    assert_default_root_path(&sandbox, stdout.trim(), "wt2");
    assert_eq!(
        branch_at(
            &sandbox,
            &sandbox.root.join(".forge").join("worktrees").join("wt2")
        ),
        "hotfix/a"
    );
}

#[test]
fn create_path_option_overrides_target_directory() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let expected = sandbox.root.join("elsewhere").join("custom-wt");
    let output = sandbox.forge(&[
        "worktree",
        "create",
        "wt3",
        "--path",
        &expected.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_stdout_is_only_path_line(&output, &expected);
    assert!(expected.is_dir());
    assert_eq!(branch_at(&sandbox, &expected), "wt3");
}

#[test]
fn create_worktrees_root_option_overrides_default_root() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let root = sandbox.root.join("custom-root");
    let expected = root.join("wt4");
    let output = sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &root.to_string_lossy(),
        "create",
        "wt4",
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_stdout_is_only_path_line(&output, &expected);
    assert!(expected.is_dir());
    assert!(
        !sandbox
            .root
            .join(".forge")
            .join("worktrees")
            .join("wt4")
            .exists(),
        "default root must stay untouched"
    );
}

#[test]
fn create_path_beats_worktrees_root() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let root = sandbox.root.join("root-wins-never");
    let expected = sandbox.root.join("path-wins");
    let output = sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &root.to_string_lossy(),
        "create",
        "wt5",
        "--path",
        &expected.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_stdout_is_only_path_line(&output, &expected);
    assert!(expected.is_dir());
    assert!(!root.exists(), "--path must suppress --worktrees-root");
}

#[test]
fn create_json_emits_strict_three_field_object_for_new_worktree() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt6"]);
    assert_default_root_path(&sandbox, created["path"].as_str().expect("path"), "wt6");
    assert_eq!(created["created"], serde_json::json!(true));
    assert_eq!(created["diagnostics"], serde_json::json!([]));
}

#[test]
fn create_idempotent_second_call_exits_zero_with_created_false() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let first = create_json(&sandbox, &["wt7"]);
    assert_eq!(first["created"], serde_json::json!(true));
    let second = create_json(&sandbox, &["wt7"]);
    assert_eq!(second["path"], first["path"]);
    assert_eq!(second["created"], serde_json::json!(false));
    assert_eq!(second["diagnostics"], serde_json::json!([]));
}

#[test]
fn create_idempotent_with_include_reports_ignored_diagnostic() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    std::fs::write(sandbox.root.join("a.txt"), "payload\n").expect("write a.txt");
    sandbox.commit_all("init");

    let first = create_json(&sandbox, &["wt8", "--include", "a.txt"]);
    assert_eq!(first["created"], serde_json::json!(true));
    assert_eq!(first["diagnostics"], serde_json::json!([]));

    let second = create_json(&sandbox, &["wt8", "--include", "a.txt"]);
    assert_eq!(second["created"], serde_json::json!(false));
    assert_eq!(
        second["diagnostics"],
        serde_json::json!(["idempotent_includes_ignored: count=1"])
    );
}

#[test]
fn create_outside_git_repository_exits_two() {
    let sandbox = TestSandbox::new();

    let output = sandbox.forge(&["worktree", "create", "wt9"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, Vec::<u8>::new());

    let json_output = sandbox.forge(&["worktree", "create", "wt9", "--json"]);
    assert_eq!(json_output.status.code(), Some(2));
}

#[test]
fn create_relative_path_and_worktrees_root_normalize_against_process_cwd() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.forge_stdout(&["worktree", "create", "base"]);
    let subdir = sandbox
        .root
        .join(".forge")
        .join("worktrees")
        .join("base")
        .join("src");
    std::fs::create_dir_all(&subdir).expect("mkdir src");

    let path_expected = subdir.join("out").join("rel-wt");
    let output = forge_from(
        &subdir,
        &sandbox,
        &[
            "worktree",
            "create",
            "rel-wt",
            "--path",
            &path_expected.to_string_lossy(),
            "--json",
        ],
    );
    let created = parse_create_json(&output);
    assert_eq!(
        created["path"].as_str().expect("path"),
        path_expected.to_string_lossy()
    );
    assert_eq!(created["created"], serde_json::json!(true));
    assert!(path_expected.is_dir());

    let output = forge_from(
        &subdir,
        &sandbox,
        &[
            "worktree",
            "--worktrees-root",
            "wtr",
            "create",
            "rel-root",
            "--json",
        ],
    );
    let created = parse_create_json(&output);
    assert_eq!(
        created["path"].as_str().expect("path"),
        subdir.join("wtr").join("rel-root").to_string_lossy()
    );
    assert_eq!(created["created"], serde_json::json!(true));
    assert!(subdir.join("wtr").join("rel-root").is_dir());
}
