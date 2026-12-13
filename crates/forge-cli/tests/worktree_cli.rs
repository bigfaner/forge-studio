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

    pub(crate) fn git_in(cwd: &Path, sandbox: &TestSandbox, args: &[&str]) -> String {
        let mut cmd = std::process::Command::new("git");
        cmd.args(args).current_dir(cwd);
        cmd.env("GIT_CONFIG_GLOBAL", &sandbox.git_config_global);
        cmd.env("GIT_CONFIG_NOSYSTEM", "1");
        let output = cmd.output().expect("git command");
        assert!(
            output.status.success(),
            "git {:?} failed in {:?}: {}",
            args,
            cwd,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub(crate) fn parse_list_json(output: &Output) -> Vec<serde_json::Value> {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value.as_object().expect("list --json must be an object");
        let keys: Vec<_> = object.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec!["worktrees"],
            "list --json must be a single object with only worktrees"
        );
        object["worktrees"]
            .as_array()
            .expect("worktrees array")
            .clone()
    }

    pub(crate) fn assert_entry_keys(entry: &serde_json::Value) {
        let keys: Vec<_> = entry
            .as_object()
            .expect("entry must be an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            vec![
                "bare", "branch", "detached", "head", "is_main", "name", "path", "prunable"
            ],
            "each worktrees element must carry exactly the 8 contract fields"
        );
    }

    pub(crate) fn entry_for<'a>(
        entries: &'a [serde_json::Value],
        branch: &str,
    ) -> &'a serde_json::Value {
        entries
            .iter()
            .find(|entry| entry["branch"].as_str() == Some(branch))
            .unwrap_or_else(|| panic!("no worktree entry with branch {branch}"))
    }
}

use std::path::PathBuf;

use harness::{
    assert_default_root_path, assert_entry_keys, assert_stdout_is_only_path_line, branch_at,
    create_json, entry_for, forge_from, git_in, parse_create_json, parse_list_json,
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

#[test]
fn create_from_branch_heads_new_worktree_at_source_sha_and_copies_includes() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    std::fs::write(sandbox.root.join("a.txt"), "alpha\n").expect("write a.txt");
    std::fs::create_dir_all(sandbox.root.join("nested").join("dir")).expect("mkdir nested/dir");
    std::fs::write(
        sandbox.root.join("nested").join("dir").join("config.txt"),
        "cfg\n",
    )
    .expect("write config.txt");
    sandbox.commit_all("init");
    sandbox.git(&["branch", "base"]);
    std::fs::write(sandbox.root.join("a.txt"), "beta\n").expect("advance a.txt");
    sandbox.commit_all("advance main");

    let created = create_json(
        &sandbox,
        &[
            "wt-from",
            "--from",
            "base",
            "--include",
            "a.txt",
            "--include",
            "nested/dir/config.txt",
        ],
    );
    assert_eq!(created["created"], serde_json::json!(true));
    assert_eq!(created["diagnostics"], serde_json::json!([]));
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    assert_default_root_path(&sandbox, wt_path.to_string_lossy().as_ref(), "wt-from");

    let base_sha = git_in(&sandbox.root, &sandbox, &["rev-parse", "base"]);
    let wt_head = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    assert_eq!(
        wt_head.trim(),
        base_sha.trim(),
        "HEAD must equal source branch SHA"
    );

    assert_eq!(
        std::fs::read(wt_path.join("a.txt")).expect("read copied a.txt"),
        b"beta\n".to_vec(),
        "include copies the main checkout's current file bytes"
    );
    assert_eq!(
        std::fs::read(wt_path.join("nested").join("dir").join("config.txt"))
            .expect("read copied nested config"),
        b"cfg\n".to_vec(),
        "include must auto-create missing parent directories"
    );
}

#[test]
fn create_degrades_to_exit_zero_with_fetch_prune_failed_diagnostic() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.add_remote_origin(&sandbox.root.join("missing-origin"));

    let created = create_json(&sandbox, &["wt-json-degrade"]);
    assert_eq!(created["created"], serde_json::json!(true));
    let diagnostics = created["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert_eq!(
        diagnostics.len(),
        1,
        "exactly one fetch degradation diagnostic"
    );
    let line = diagnostics[0].as_str().expect("diagnostic string");
    assert!(
        line.starts_with("fetch_prune_failed:"),
        "diagnostic must carry the fetch_prune_failed code token, got {line:?}"
    );

    let output = sandbox.forge(&["worktree", "create", "wt-text-degrade"]);
    assert_eq!(output.status.code(), Some(0));
    let expected = sandbox
        .root
        .join(".forge")
        .join("worktrees")
        .join("wt-text-degrade");
    assert_stdout_is_only_path_line(&output, &expected);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("warning: [fetch_prune_failed]"),
        "stderr must carry the warning line, got {stderr:?}"
    );
}

#[test]
fn list_text_and_json_contract_covers_all_registered_worktrees() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.forge_stdout(&["worktree", "create", "wt1"]);
    sandbox.forge_stdout(&["worktree", "create", "wt2", "--branch", "feat/x"]);
    sandbox.git(&["branch", "ext-branch"]);
    let ext = sandbox.root.join("ext-wt");
    sandbox.git(&[
        "worktree",
        "add",
        ext.to_string_lossy().as_ref(),
        "ext-branch",
    ]);

    let text = sandbox.forge(&["worktree", "list"]);
    assert_eq!(text.status.code(), Some(0));
    let lines: Vec<String> = String::from_utf8_lossy(&text.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), 4, "one line per worktree: main + 3 registered");
    assert_eq!(
        lines[0],
        format!(
            "- main {}",
            sandbox.root.to_string_lossy().replace('\\', "/")
        ),
        "main checkout renders as `- -` prefixed line"
    );
    assert_eq!(
        lines[1],
        format!(
            "wt1 wt1 {}",
            sandbox
                .root
                .join(".forge")
                .join("worktrees")
                .join("wt1")
                .to_string_lossy()
                .replace('\\', "/")
        )
    );
    assert!(lines[2].starts_with("wt2 feat/x "));
    assert!(
        lines[3].starts_with("- ext-branch "),
        "external worktree outside the worktrees root has no name column"
    );

    let entries = parse_list_json(&sandbox.forge(&["worktree", "list", "--json"]));
    assert_eq!(entries.len(), 4);
    for entry in &entries {
        assert_entry_keys(entry);
    }
    let first = &entries[0];
    assert_eq!(first["is_main"], serde_json::json!(true));
    assert!(first["name"].is_null(), "main checkout name must be null");
    assert_eq!(first["branch"], serde_json::json!("main"));

    let wt1 = entry_for(&entries, "wt1");
    assert_eq!(wt1["name"], serde_json::json!("wt1"));
    assert_eq!(wt1["is_main"], serde_json::json!(false));
    assert_eq!(wt1["detached"], serde_json::json!(false));
    assert_eq!(wt1["bare"], serde_json::json!(false));
    assert_eq!(wt1["prunable"], serde_json::json!(false));
    let head = wt1["head"].as_str().expect("head sha string");
    assert!(
        head.chars().all(|c| c.is_ascii_hexdigit()) && head.len() >= 7,
        "head must be a commit SHA, got {head:?}"
    );
    let wt2 = entry_for(&entries, "feat/x");
    assert_eq!(wt2["name"], serde_json::json!("wt2"));
    let ext = entry_for(&entries, "ext-branch");
    assert!(ext["name"].is_null(), "external worktree name must be null");
}

#[test]
fn list_json_bare_main_checkout_reports_null_name_branch_and_head() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.forge_stdout(&["worktree", "create", "wt1"]);
    sandbox.git(&[
        "clone",
        "--bare",
        sandbox.root.to_string_lossy().as_ref(),
        "bare.git",
    ]);
    let bare = sandbox.root.join("bare.git");
    let ext = sandbox.root.join("ext-from-bare");
    git_in(
        &bare,
        &sandbox,
        &["worktree", "add", ext.to_string_lossy().as_ref(), "main"],
    );

    let output = forge_from(&ext, &sandbox, &["worktree", "list", "--json"]);
    let entries = parse_list_json(&output);
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        assert_entry_keys(entry);
    }
    let bare_entry = &entries[0];
    assert_eq!(bare_entry["is_main"], serde_json::json!(true));
    assert_eq!(bare_entry["bare"], serde_json::json!(true));
    assert!(bare_entry["name"].is_null());
    assert!(
        bare_entry["branch"].is_null(),
        "bare checkout has no branch"
    );
    assert!(
        bare_entry["head"].is_null(),
        "bare main checkout without HEAD line must render head null"
    );
    assert_eq!(
        bare_entry["path"],
        serde_json::json!(bare.to_string_lossy().replace('\\', "/"))
    );
    let ext_entry = &entries[1];
    assert!(
        ext_entry["name"].is_null(),
        "external directory name must be null"
    );
    assert_eq!(ext_entry["branch"], serde_json::json!("main"));
    let ext_head = ext_entry["head"]
        .as_str()
        .expect("external worktree head sha");
    assert!(
        ext_head.chars().all(|c| c.is_ascii_hexdigit()) && ext_head.len() >= 7,
        "head must be a commit SHA, got {ext_head:?}"
    );
}
