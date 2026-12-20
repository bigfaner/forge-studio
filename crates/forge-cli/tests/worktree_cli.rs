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
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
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
        let mut expected = sandbox.root.join(".forge").join("worktrees");
        for component in name.split('/') {
            expected = expected.join(component);
        }
        assert_eq!(Path::new(actual), expected.as_path());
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
        let mut cmd = forge_command(cwd, &sandbox.root, &sandbox.git_config_global);
        cmd.args(args);
        cmd.output().expect("forge run")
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

    pub(crate) fn parse_remove_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value.as_object().expect("remove --json must be an object");
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["branch_deleted", "diagnostics", "path"],
            "remove --json must have exactly path/branch_deleted/diagnostics fields"
        );
        assert!(object["path"].is_string());
        assert!(object["branch_deleted"].is_boolean());
        assert!(object["diagnostics"].is_array());
        value
    }

    pub(crate) fn parse_checkout_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value
            .as_object()
            .expect("checkout --json must be an object");
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["branch", "created_branch", "diagnostics", "path"],
            "checkout --json must have exactly path/branch/created_branch/diagnostics fields"
        );
        assert!(object["path"].is_string());
        assert!(object["branch"].is_string());
        assert!(object["created_branch"].is_boolean());
        assert!(object["diagnostics"].is_array());
        value
    }

    pub(crate) fn parse_status_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value.as_object().expect("status --json must be an object");
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["branch", "head", "uncommitted", "unpushed", "upstream"],
            "status --json must carry exactly the five contract fields"
        );
        value
    }

    pub(crate) fn parse_push_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(0),
            "stdout={:?} stderr={:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON object on stdout");
        let object = value.as_object().expect("push --json must be an object");
        let keys: Vec<_> = object.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["pushed"], "push --json must be only pushed");
        value
    }

    pub(crate) fn bare_refs(sandbox: &TestSandbox, bare: &Path) -> String {
        git_in(
            bare,
            sandbox,
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        )
    }

    pub(crate) fn parse_error_json(output: &Output) -> serde_json::Value {
        assert_eq!(
            output.status.code(),
            Some(2),
            "stdout={:?} stderr={:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("single JSON error object on stdout");
        let object = value.as_object().expect("error object");
        let keys: Vec<_> = object.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["code", "message"]);
        assert!(object["code"].is_string());
        assert!(object["message"].is_string());
        value
    }

    pub(crate) fn commit_in(cwd: &Path, sandbox: &TestSandbox, message: &str) {
        git_in(cwd, sandbox, &["add", "."]);
        git_in(cwd, sandbox, &["commit", "-m", message]);
    }

    pub(crate) fn branch_list_is_empty(sandbox: &TestSandbox, branch: &str) -> bool {
        git_in(&sandbox.root, sandbox, &["branch", "--list", branch])
            .trim()
            .is_empty()
    }

    pub(crate) fn assert_entry_keys(entry: &serde_json::Value) {
        let mut keys: Vec<_> = entry
            .as_object()
            .expect("entry must be an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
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
    assert_default_root_path, assert_entry_keys, assert_stdout_is_only_path_line, bare_refs,
    branch_at, branch_list_is_empty, commit_in, create_json, entry_for, forge_from, git_in,
    parse_checkout_json, parse_create_json, parse_error_json, parse_list_json, parse_push_json,
    parse_remove_json, parse_status_json, registered_worktrees,
};
use worktree_cli_support::TestSandbox;

#[cfg(test)]
mod cross_contract_harness {
    use std::process::Output;

    use super::worktree_cli_support::{TestSandbox, forge_command};

    pub(crate) fn forge_with_env(
        sandbox: &TestSandbox,
        envs: &[(&str, &str)],
        args: &[&str],
    ) -> Output {
        let mut cmd = forge_command(&sandbox.root, &sandbox.root, &sandbox.git_config_global);
        for (key, value) in envs {
            cmd.env(key, value);
        }
        cmd.args(args);
        cmd.output().expect("forge run")
    }

    pub(crate) fn assert_text_failure(output: &Output) {
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, Vec::<u8>::new());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("ERR_"),
            "text failure mode must carry the error code on stderr, got {stderr:?}"
        );
    }
}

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

#[test]
fn remove_clean_tree_exits_zero_and_deletes_directory() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-rm"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    assert!(wt_path.is_dir());

    let removed = parse_remove_json(&sandbox.forge(&["worktree", "remove", "wt-rm", "--json"]));
    assert_eq!(
        removed["path"],
        serde_json::json!(wt_path.to_string_lossy().replace('\\', "/"))
    );
    assert_eq!(removed["branch_deleted"], serde_json::json!(false));
    assert_eq!(removed["diagnostics"], serde_json::json!([]));
    assert!(!wt_path.exists(), "worktree directory must be deleted");
    assert!(
        registered_worktrees(&sandbox)
            .iter()
            .all(|entry| entry["path"] != removed["path"]),
        "removed worktree must no longer be registered"
    );
}

#[test]
fn remove_dirty_tree_without_force_rejects_with_err_worktree_dirty() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-dirty"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::write(wt_path.join("untracked.txt"), "dirty\n").expect("write untracked file");

    let text = sandbox.forge(&["worktree", "remove", "wt-dirty"]);
    assert_eq!(text.status.code(), Some(2));
    assert_eq!(text.stdout, Vec::<u8>::new());
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(
        stderr.contains("ERR_WORKTREE_DIRTY"),
        "text mode stderr must carry the error code, got {stderr:?}"
    );

    let error = parse_error_json(&sandbox.forge(&["worktree", "remove", "wt-dirty", "--json"]));
    assert_eq!(error["code"], serde_json::json!("ERR_WORKTREE_DIRTY"));

    assert!(wt_path.is_dir(), "rejected remove must keep the tree");
    assert_eq!(branch_at(&sandbox, &wt_path), "wt-dirty");
}

#[test]
fn remove_force_delete_branch_deletes_directory_and_unmerged_branch() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-del"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::write(wt_path.join("work.txt"), "unmerged\n").expect("write work file");
    commit_in(&wt_path, &sandbox, "work on wt-del");

    let removed = parse_remove_json(&sandbox.forge(&[
        "worktree",
        "remove",
        "wt-del",
        "--force",
        "--delete-branch",
        "--json",
    ]));
    assert_eq!(
        removed["path"],
        serde_json::json!(wt_path.to_string_lossy().replace('\\', "/"))
    );
    assert_eq!(removed["branch_deleted"], serde_json::json!(true));
    assert_eq!(removed["diagnostics"], serde_json::json!([]));
    assert!(!wt_path.exists(), "--force must delete the directory");
    assert!(
        branch_list_is_empty(&sandbox, "wt-del"),
        "--delete-branch must delete the branch even when unmerged (--force uses -D)"
    );
}

#[test]
fn remove_detached_tree_delete_branch_skips_with_diagnostic() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-det"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    let sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    git_in(&wt_path, &sandbox, &["checkout", "--detach"]);

    let removed = parse_remove_json(&sandbox.forge(&[
        "worktree",
        "remove",
        "wt-det",
        "--delete-branch",
        "--json",
    ]));
    assert_eq!(removed["branch_deleted"], serde_json::json!(false));
    assert_eq!(
        removed["diagnostics"],
        serde_json::json!([format!(
            "remove_detached_branch_skipped: branch={}",
            sha.trim()
        )])
    );
    assert!(
        !wt_path.exists(),
        "worktree directory must still be deleted"
    );
}

#[test]
fn remove_delete_branch_occupied_by_main_checkout_exits_zero_with_diagnostic() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-occ"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::write(wt_path.join("work.txt"), "unmerged\n").expect("write work file");
    commit_in(&wt_path, &sandbox, "work on wt-occ");
    git_in(
        &sandbox.root,
        &sandbox,
        &["checkout", "--ignore-other-worktrees", "wt-occ"],
    );

    let removed = parse_remove_json(&sandbox.forge(&[
        "worktree",
        "remove",
        "wt-occ",
        "--delete-branch",
        "--json",
    ]));
    assert_eq!(
        removed["path"],
        serde_json::json!(wt_path.to_string_lossy().replace('\\', "/"))
    );
    assert_eq!(removed["branch_deleted"], serde_json::json!(false));
    assert_eq!(
        removed["diagnostics"],
        serde_json::json!(["branch_still_checked_out: branch=wt-occ"])
    );
    assert!(
        !wt_path.exists(),
        "worktree directory must still be deleted"
    );
    assert!(
        !branch_list_is_empty(&sandbox, "wt-occ"),
        "occupied branch must survive the remove"
    );
}

#[test]
fn slash_name_target_resolves_by_name_across_remove_status_push_checkout() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["feature/x"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    assert_default_root_path(&sandbox, wt_path.to_string_lossy().as_ref(), "feature/x");

    let report = parse_status_json(&sandbox.forge(&["worktree", "status", "feature/x", "--json"]));
    assert_eq!(report["branch"], serde_json::json!("feature/x"));

    let bare = sandbox.root.join("origin.git");
    git_in(
        &sandbox.root,
        &sandbox,
        &[
            "clone",
            "--bare",
            sandbox.root.to_string_lossy().as_ref(),
            "origin.git",
        ],
    );
    sandbox.add_remote_origin(&bare);
    let pushed = parse_push_json(&sandbox.forge(&["worktree", "push", "feature/x", "--json"]));
    assert_eq!(pushed["pushed"], serde_json::json!(true));
    let head_sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    let origin_sha = git_in(&bare, &sandbox, &["rev-parse", "refs/heads/feature/x"]);
    assert_eq!(origin_sha.trim(), head_sha.trim());

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "side",
        "--worktree",
        "feature/x",
        "--create",
        "--json",
    ]));
    assert_eq!(switched["branch"], serde_json::json!("side"));
    assert_eq!(branch_at(&sandbox, &wt_path), "side");

    let removed = parse_remove_json(&sandbox.forge(&[
        "worktree",
        "remove",
        "feature/x",
        "--delete-branch",
        "--json",
    ]));
    assert_eq!(
        removed["path"],
        serde_json::json!(wt_path.to_string_lossy().replace('\\', "/"))
    );
    assert_eq!(removed["branch_deleted"], serde_json::json!(true));
    assert!(!wt_path.exists(), "removed worktree directory must be gone");
}

#[test]
fn checkout_local_branch_json_contract_switches_existing_worktree() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.git(&["branch", "feature/y"]);

    let created = create_json(&sandbox, &["wt-co"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "feature/y",
        "--worktree",
        "wt-co",
        "--json",
    ]));
    assert_eq!(
        switched["path"],
        serde_json::json!(wt_path.to_string_lossy())
    );
    assert_eq!(switched["branch"], serde_json::json!("feature/y"));
    assert_eq!(switched["created_branch"], serde_json::json!(false));
    assert_eq!(switched["diagnostics"], serde_json::json!([]));
    assert_eq!(branch_at(&sandbox, &wt_path), "feature/y");
    assert!(
        wt_path.join(".git").exists() || wt_path.join(".git").is_file(),
        "checkout must stay inside the same worktree directory"
    );
}

#[test]
fn checkout_via_worktree_name_reuses_target_tree_with_preset_file() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-file"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::write(wt_path.join("preset.txt"), "preset\n").expect("write preset file");
    commit_in(&wt_path, &sandbox, "preset in wt-file");
    git_in(&wt_path, &sandbox, &["branch", "other"]);

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "other",
        "--worktree",
        "wt-file",
        "--json",
    ]));
    assert_eq!(switched["branch"], serde_json::json!("other"));
    assert_eq!(switched["created_branch"], serde_json::json!(false));
    assert_eq!(branch_at(&sandbox, &wt_path), "other");
    assert_eq!(
        std::fs::read(wt_path.join("preset.txt")).expect("read preset file"),
        b"preset\n".to_vec(),
        "preset file must survive the switch, proving worktree reuse"
    );
}

#[test]
fn checkout_origin_only_branch_creates_local_tracking_branch() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.git(&["branch", "feat/remote"]);
    sandbox.git(&[
        "clone",
        "--bare",
        sandbox.root.to_string_lossy().as_ref(),
        "origin.git",
    ]);
    sandbox.git(&["branch", "-D", "feat/remote"]);
    sandbox.add_remote_origin(&sandbox.root.join("origin.git"));

    let created = create_json(&sandbox, &["wt-remote"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "feat/remote",
        "--worktree",
        "wt-remote",
        "--json",
    ]));
    assert_eq!(switched["branch"], serde_json::json!("feat/remote"));
    assert_eq!(switched["created_branch"], serde_json::json!(true));
    assert_eq!(switched["diagnostics"], serde_json::json!([]));
    assert_eq!(branch_at(&sandbox, &wt_path), "feat/remote");
    let upstream = git_in(
        &wt_path,
        &sandbox,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    );
    assert_eq!(upstream.trim(), "origin/feat/remote");
}

#[test]
fn checkout_create_flag_creates_and_switches_branch() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-cr"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "brand-new",
        "--worktree",
        "wt-cr",
        "--create",
        "--json",
    ]));
    assert_eq!(switched["branch"], serde_json::json!("brand-new"));
    assert_eq!(switched["created_branch"], serde_json::json!(true));
    assert_eq!(switched["diagnostics"], serde_json::json!([]));
    assert_eq!(branch_at(&sandbox, &wt_path), "brand-new");
}

#[test]
fn checkout_from_flag_creates_branch_at_source_sha() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    std::fs::write(sandbox.root.join("a.txt"), "beta\n").expect("advance a.txt");
    sandbox.commit_all("advance main");
    sandbox.git(&["branch", "anchor", "HEAD~1"]);

    let created = create_json(&sandbox, &["wt-fr"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let switched = parse_checkout_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "new-from",
        "--worktree",
        "wt-fr",
        "--from",
        "anchor",
        "--json",
    ]));
    assert_eq!(switched["branch"], serde_json::json!("new-from"));
    assert_eq!(switched["created_branch"], serde_json::json!(true));
    assert_eq!(switched["diagnostics"], serde_json::json!([]));
    let anchor_sha = git_in(&sandbox.root, &sandbox, &["rev-parse", "anchor"]);
    let wt_head = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    assert_eq!(
        wt_head.trim(),
        anchor_sha.trim(),
        "new branch must start at the --from source SHA"
    );
}

#[test]
fn checkout_missing_branch_without_flags_exits_two_with_err_branch_not_found() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let created = create_json(&sandbox, &["wt-nf"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let error = parse_error_json(&sandbox.forge(&[
        "worktree",
        "checkout",
        "ghost",
        "--worktree",
        "wt-nf",
        "--json",
    ]));
    assert_eq!(error["code"], serde_json::json!("ERR_BRANCH_NOT_FOUND"));

    let text = sandbox.forge(&["worktree", "checkout", "ghost", "--worktree", "wt-nf"]);
    assert_eq!(text.status.code(), Some(2));
    assert_eq!(text.stdout, Vec::<u8>::new());
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(
        stderr.contains("ERR_BRANCH_NOT_FOUND"),
        "text mode stderr must carry the error code, got {stderr:?}"
    );
    assert!(
        branch_list_is_empty(&sandbox, "ghost"),
        "rejected checkout must not silently create the branch"
    );
    assert_eq!(branch_at(&sandbox, &wt_path), "wt-nf");
}

#[test]
fn checkout_defaults_to_current_directory_worktree() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    sandbox.git(&["branch", "feature/z"]);

    let created = create_json(&sandbox, &["wt-cwd"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));

    let switched = parse_checkout_json(&forge_from(
        &wt_path,
        &sandbox,
        &["worktree", "checkout", "feature/z", "--json"],
    ));
    assert_eq!(
        switched["path"],
        serde_json::json!(wt_path.to_string_lossy())
    );
    assert_eq!(switched["branch"], serde_json::json!("feature/z"));
    assert_eq!(switched["created_branch"], serde_json::json!(false));
    assert_eq!(switched["diagnostics"], serde_json::json!([]));
    assert_eq!(branch_at(&sandbox, &wt_path), "feature/z");
}

#[cfg(test)]
fn status_fixture() -> (TestSandbox, PathBuf) {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    let created = create_json(&sandbox, &["wt-s"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::create_dir_all(wt_path.join("docs")).expect("mkdir docs");
    std::fs::write(wt_path.join("docs").join("note.txt"), "note\n").expect("write tracked file");
    commit_in(&wt_path, &sandbox, "work in wt-s");
    std::fs::write(wt_path.join("untracked.txt"), "dirty\n").expect("write untracked file");
    (sandbox, wt_path)
}

#[test]
fn status_target_forms_name_path_and_cwd_are_field_identical() {
    let (sandbox, wt_path) = status_fixture();
    let wt_path_str = wt_path.to_string_lossy().into_owned();
    let subdir = wt_path.join("docs");

    let run_text = |args: &[&str], cwd: Option<&PathBuf>| {
        let output = match cwd {
            Some(dir) => forge_from(dir, &sandbox, args),
            None => sandbox.forge(args),
        };
        assert_eq!(
            output.status.code(),
            Some(0),
            "status {args:?} stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    let by_name = run_text(&["worktree", "status", "wt-s"], None);
    let by_path = run_text(&["worktree", "status", wt_path_str.as_str()], None);
    let by_cwd = run_text(&["worktree", "status"], Some(&wt_path));
    let by_cwd_subdir = run_text(&["worktree", "status"], Some(&subdir));
    assert_eq!(by_name, by_path, "name and path forms must be identical");
    assert_eq!(by_name, by_cwd, "cwd form must match name form");
    assert_eq!(
        by_name, by_cwd_subdir,
        "subdir cwd form must match name form"
    );
    assert_eq!(by_name.lines().next().expect("branch line"), "branch: wt-s");

    let json_by_name = parse_status_json(&sandbox.forge(&["worktree", "status", "wt-s", "--json"]));
    let json_by_path =
        parse_status_json(&sandbox.forge(&["worktree", "status", wt_path_str.as_str(), "--json"]));
    let json_by_cwd = parse_status_json(&forge_from(
        &wt_path,
        &sandbox,
        &["worktree", "status", "--json"],
    ));
    let json_by_cwd_subdir = parse_status_json(&forge_from(
        &subdir,
        &sandbox,
        &["worktree", "status", "--json"],
    ));
    assert_eq!(json_by_name, json_by_path);
    assert_eq!(json_by_name, json_by_cwd);
    assert_eq!(json_by_name, json_by_cwd_subdir);
    assert_eq!(json_by_name["branch"], serde_json::json!("wt-s"));
    assert_eq!(
        json_by_name["uncommitted"],
        serde_json::json!(["?? untracked.txt"])
    );
}

#[cfg(test)]
fn push_fixture() -> (TestSandbox, PathBuf, PathBuf) {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    let bare = sandbox.root.join("origin.git");
    git_in(
        &sandbox.root,
        &sandbox,
        &[
            "clone",
            "--bare",
            sandbox.root.to_string_lossy().as_ref(),
            "origin.git",
        ],
    );
    sandbox.add_remote_origin(&bare);
    let created = create_json(&sandbox, &["wt-p"]);
    let wt_path = PathBuf::from(created["path"].as_str().expect("path"));
    std::fs::write(wt_path.join("work.txt"), "work\n").expect("write work file");
    commit_in(&wt_path, &sandbox, "work in wt-p");
    (sandbox, wt_path, bare)
}

#[test]
fn push_target_forms_name_path_and_cwd_are_field_identical() {
    let (sandbox, wt_path, bare) = push_fixture();
    let wt_path_str = wt_path.to_string_lossy().into_owned();
    let subdir = wt_path.join("docs");
    std::fs::create_dir_all(&subdir).expect("mkdir docs");

    let run_push_text = |args: &[&str], cwd: Option<&PathBuf>| {
        let output = match cwd {
            Some(dir) => forge_from(dir, &sandbox, args),
            None => sandbox.forge(args),
        };
        assert_eq!(
            output.status.code(),
            Some(0),
            "push {args:?} stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    let by_name = run_push_text(&["worktree", "push", "wt-p"], None);
    let by_path = run_push_text(&["worktree", "push", wt_path_str.as_str()], None);
    let by_cwd = run_push_text(&["worktree", "push"], Some(&wt_path));
    let by_cwd_subdir = run_push_text(&["worktree", "push"], Some(&subdir));
    assert_eq!(by_name, by_path, "name and path forms must be identical");
    assert_eq!(by_name, by_cwd, "cwd form must match name form");
    assert_eq!(
        by_name, by_cwd_subdir,
        "subdir cwd form must match name form"
    );
    assert_eq!(by_name, "pushed origin wt-p\n", "text mode contract line");

    let json_by_name = parse_push_json(&sandbox.forge(&["worktree", "push", "wt-p", "--json"]));
    let json_by_path =
        parse_push_json(&sandbox.forge(&["worktree", "push", wt_path_str.as_str(), "--json"]));
    let json_by_cwd = parse_push_json(&forge_from(
        &wt_path,
        &sandbox,
        &["worktree", "push", "--json"],
    ));
    assert_eq!(json_by_name, json_by_path);
    assert_eq!(json_by_name, json_by_cwd);
    assert_eq!(json_by_name["pushed"], serde_json::json!(true));

    let pushed_sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    let origin_sha = git_in(&bare, &sandbox, &["rev-parse", "refs/heads/wt-p"]);
    assert_eq!(
        origin_sha.trim(),
        pushed_sha.trim(),
        "remote must gain refs/heads/wt-p at the worktree HEAD"
    );
}

#[test]
fn status_json_with_upstream_reports_numeric_unpushed_count() {
    let (sandbox, wt_path, _bare) = push_fixture();
    git_in(&wt_path, &sandbox, &["push", "-u", "origin", "wt-p"]);
    std::fs::write(wt_path.join("more.txt"), "more\n").expect("write more file");
    commit_in(&wt_path, &sandbox, "second commit ahead");

    let report = parse_status_json(&sandbox.forge(&["worktree", "status", "wt-p", "--json"]));
    assert_eq!(report["branch"], serde_json::json!("wt-p"));
    assert!(report["head"].is_string());
    assert_eq!(report["uncommitted"], serde_json::json!([]));
    assert_eq!(report["upstream"], serde_json::json!("origin/wt-p"));
    assert_eq!(report["unpushed"], serde_json::json!(1));
}

#[test]
fn status_json_without_upstream_has_null_upstream_and_unpushed() {
    let (sandbox, _wt_path) = status_fixture();

    let report = parse_status_json(&sandbox.forge(&["worktree", "status", "wt-s", "--json"]));
    assert_eq!(report["branch"], serde_json::json!("wt-s"));
    assert!(
        report["upstream"].is_null(),
        "no upstream must render upstream null"
    );
    assert!(
        report["unpushed"].is_null(),
        "no upstream must render unpushed null"
    );
}

#[test]
fn status_json_detached_reports_null_branch() {
    let (sandbox, wt_path) = status_fixture();
    let sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    git_in(&wt_path, &sandbox, &["checkout", "--detach"]);

    let report = parse_status_json(&sandbox.forge(&["worktree", "status", "wt-s", "--json"]));
    assert!(
        report["branch"].is_null(),
        "detached HEAD must render branch null"
    );
    assert_eq!(
        report["head"].as_str().expect("head sha"),
        sha.trim(),
        "detached status must still report the commit SHA"
    );
}

#[test]
fn status_json_unborn_reports_null_head() {
    let sandbox = TestSandbox::new();
    let repo = sandbox.root.join("repo");
    std::fs::create_dir_all(&repo).expect("mkdir repo");
    git_in(
        &repo,
        &sandbox,
        &[
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
            "init",
        ],
    );
    git_in(&repo, &sandbox, &["config", "user.name", "forge-test"]);
    git_in(
        &repo,
        &sandbox,
        &["config", "user.email", "forge-test@example.invalid"],
    );

    let report = parse_status_json(&forge_from(
        &repo,
        &sandbox,
        &["worktree", "status", "--json"],
    ));
    assert_eq!(report["branch"], serde_json::json!("main"));
    assert!(
        report["head"].is_null(),
        "unborn repository must render head null"
    );
    assert_eq!(report["uncommitted"], serde_json::json!([]));
    assert!(report["upstream"].is_null());
    assert!(report["unpushed"].is_null());
}

#[test]
fn status_text_mode_maps_states_to_contract_lines() {
    let (sandbox, wt_path) = status_fixture();
    let sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);

    let text = sandbox.forge_stdout(&["worktree", "status", "wt-s"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        vec![
            "branch: wt-s",
            &format!("head: {}", sha.trim()),
            "?? untracked.txt",
            "upstream: (none)",
            "unpushed: (none)",
        ],
        "text mode must map states to the contract lines"
    );
}

#[test]
fn push_feature_branch_to_local_bare_origin_pushes_new_remote_ref() {
    let (sandbox, wt_path, bare) = push_fixture();

    let json = parse_push_json(&sandbox.forge(&["worktree", "push", "wt-p", "--json"]));
    assert_eq!(json["pushed"], serde_json::json!(true));

    let pushed_sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    let origin_sha = git_in(&bare, &sandbox, &["rev-parse", "refs/heads/wt-p"]);
    assert_eq!(origin_sha.trim(), pushed_sha.trim());
}

#[test]
fn push_main_branch_rejected_with_guard_code_and_remote_unchanged() {
    let (sandbox, _wt_path, bare) = push_fixture();
    let refs_before = bare_refs(&sandbox, &bare);

    let error = parse_error_json(&sandbox.forge(&["worktree", "push", "--json"]));
    assert_eq!(
        error["code"],
        serde_json::json!("ERR_PUSH_PROTECTED_BRANCH")
    );

    let text = sandbox.forge(&["worktree", "push"]);
    assert_eq!(text.status.code(), Some(2));
    assert_eq!(text.stdout, Vec::<u8>::new());
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(
        stderr.contains("ERR_PUSH_PROTECTED_BRANCH"),
        "text mode stderr must carry the guard code, got {stderr:?}"
    );

    assert_eq!(
        bare_refs(&sandbox, &bare),
        refs_before,
        "rejected push must leave remote refs unchanged"
    );
}

#[test]
fn push_detached_rejected_with_guard_code_and_remote_unchanged() {
    let (sandbox, wt_path, bare) = push_fixture();
    git_in(&wt_path, &sandbox, &["checkout", "--detach"]);
    let refs_before = bare_refs(&sandbox, &bare);

    let error = parse_error_json(&sandbox.forge(&["worktree", "push", "wt-p", "--json"]));
    assert_eq!(error["code"], serde_json::json!("ERR_PUSH_DETACHED"));

    let text = sandbox.forge(&["worktree", "push", "wt-p"]);
    assert_eq!(text.status.code(), Some(2));
    assert_eq!(text.stdout, Vec::<u8>::new());
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(
        stderr.contains("ERR_PUSH_DETACHED"),
        "text mode stderr must carry the guard code, got {stderr:?}"
    );

    assert_eq!(
        bare_refs(&sandbox, &bare),
        refs_before,
        "rejected push must leave remote refs unchanged"
    );
}

use cross_contract_harness::{assert_text_failure, forge_with_env};

#[test]
fn worktrees_root_global_option_parses_before_and_after_subcommand() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    let root = sandbox.root.join("pos-root");

    let before = parse_create_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        root.to_string_lossy().as_ref(),
        "create",
        "wt-before",
        "--json",
    ]));
    assert_eq!(
        before["path"],
        serde_json::json!(root.join("wt-before").to_string_lossy())
    );
    assert_eq!(before["created"], serde_json::json!(true));
    assert!(root.join("wt-before").is_dir());

    let after = parse_create_json(&sandbox.forge(&[
        "worktree",
        "create",
        "wt-after",
        "--worktrees-root",
        root.to_string_lossy().as_ref(),
        "--json",
    ]));
    assert_eq!(
        after["path"],
        serde_json::json!(root.join("wt-after").to_string_lossy())
    );
    assert!(root.join("wt-after").is_dir());
}

#[test]
fn worktrees_root_threads_all_six_subcommands_and_governs_name_resolution() {
    fn with_root<'a>(root_arg: &'a str, args: &[&'a str]) -> Vec<&'a str> {
        let mut full: Vec<&str> = vec!["worktree", "--worktrees-root", root_arg];
        full.extend(args.iter().copied());
        full
    }

    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");
    let bare = sandbox.root.join("origin.git");
    git_in(
        &sandbox.root,
        &sandbox,
        &[
            "clone",
            "--bare",
            sandbox.root.to_string_lossy().as_ref(),
            "origin.git",
        ],
    );
    sandbox.add_remote_origin(&bare);
    sandbox.git(&["branch", "six-b"]);

    let root = sandbox.root.join("six-root");
    let root_arg = root.to_string_lossy().into_owned();

    let created = parse_create_json(&sandbox.forge(&with_root(
        root_arg.as_str(),
        &["create", "wt-six", "--json"],
    )));
    let wt_path = root.join("wt-six");
    assert_eq!(
        created["path"],
        serde_json::json!(wt_path.to_string_lossy())
    );

    let named = parse_list_json(&sandbox.forge(&with_root(root_arg.as_str(), &["list", "--json"])));
    let six = entry_for(&named, "wt-six");
    assert_eq!(six["name"], serde_json::json!("wt-six"));

    let unnamed = parse_list_json(&sandbox.forge(&["worktree", "list", "--json"]));
    let six_unnamed = entry_for(&unnamed, "wt-six");
    assert!(
        six_unnamed["name"].is_null(),
        "without --worktrees-root the custom-root entry must lose its relative name"
    );

    let switched = parse_checkout_json(&sandbox.forge(&with_root(
        root_arg.as_str(),
        &["checkout", "six-b", "--worktree", "wt-six", "--json"],
    )));
    assert_eq!(switched["branch"], serde_json::json!("six-b"));
    assert_eq!(branch_at(&sandbox, &wt_path), "six-b");

    let report = parse_status_json(&sandbox.forge(&with_root(
        root_arg.as_str(),
        &["status", "wt-six", "--json"],
    )));
    assert_eq!(report["branch"], serde_json::json!("six-b"));
    let error = parse_error_json(&sandbox.forge(&["worktree", "status", "wt-six", "--json"]));
    assert_eq!(
        error["code"],
        serde_json::json!("ERR_TARGET_NOT_REGISTERED")
    );

    let pushed = parse_push_json(
        &sandbox.forge(&with_root(root_arg.as_str(), &["push", "wt-six", "--json"])),
    );
    assert_eq!(pushed["pushed"], serde_json::json!(true));
    let head_sha = git_in(&wt_path, &sandbox, &["rev-parse", "HEAD"]);
    let origin_sha = git_in(&bare, &sandbox, &["rev-parse", "refs/heads/six-b"]);
    assert_eq!(origin_sha.trim(), head_sha.trim());

    let removed = parse_remove_json(&sandbox.forge(&with_root(
        root_arg.as_str(),
        &["remove", "wt-six", "--json"],
    )));
    assert_eq!(
        removed["path"],
        serde_json::json!(wt_path.to_string_lossy().replace('\\', "/"))
    );
    assert!(!wt_path.exists());
    let error = parse_error_json(&sandbox.forge(&with_root(
        root_arg.as_str(),
        &["remove", "wt-six", "--json"],
    )));
    assert_eq!(
        error["code"],
        serde_json::json!("ERR_TARGET_NOT_REGISTERED")
    );
}

#[test]
fn worktree_commands_ignore_worktrees_root_environment_variables() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let baseline_create =
        parse_create_json(&sandbox.forge(&["worktree", "create", "wt-env-a", "--json"]));
    assert_default_root_path(
        &sandbox,
        baseline_create["path"].as_str().expect("path"),
        "wt-env-a",
    );

    let env_dir_f = sandbox.root.join("env-root-f");
    let injected_create = parse_create_json(&forge_with_env(
        &sandbox,
        &[("FORGE_WORKTREES_DIR", env_dir_f.to_string_lossy().as_ref())],
        &["worktree", "create", "wt-env-b", "--json"],
    ));
    assert_default_root_path(
        &sandbox,
        injected_create["path"].as_str().expect("path"),
        "wt-env-b",
    );
    assert!(
        !env_dir_f.exists(),
        "FORGE_WORKTREES_DIR must not influence the create path"
    );

    let env_dir_w = sandbox.root.join("env-root-w");
    let injected_create = parse_create_json(&forge_with_env(
        &sandbox,
        &[("WORKTREES_ROOT", env_dir_w.to_string_lossy().as_ref())],
        &["worktree", "create", "wt-env-c", "--json"],
    ));
    assert_default_root_path(
        &sandbox,
        injected_create["path"].as_str().expect("path"),
        "wt-env-c",
    );
    assert!(
        !env_dir_w.exists(),
        "WORKTREES_ROOT must not influence the create path"
    );

    let control = sandbox.forge(&["worktree", "list", "--json"]);
    let with_env = forge_with_env(
        &sandbox,
        &[
            ("FORGE_WORKTREES_DIR", env_dir_f.to_string_lossy().as_ref()),
            ("WORKTREES_ROOT", env_dir_w.to_string_lossy().as_ref()),
        ],
        &["worktree", "list", "--json"],
    );
    assert_eq!(
        with_env.stdout, control.stdout,
        "list stdout must be byte-identical with injected environment variables"
    );

    let status_control = sandbox.forge(&["worktree", "status", "wt-env-a", "--json"]);
    let status_with_env = forge_with_env(
        &sandbox,
        &[("FORGE_WORKTREES_DIR", env_dir_f.to_string_lossy().as_ref())],
        &["worktree", "status", "wt-env-a", "--json"],
    );
    assert_eq!(
        status_with_env.stdout, status_control.stdout,
        "status stdout must be byte-identical with injected environment variables"
    );
}

#[test]
fn create_illegal_branch_name_rejects_with_err_branch_name_invalid() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let error = parse_error_json(&sandbox.forge(&[
        "worktree",
        "create",
        "wt-illegal",
        "--branch",
        "bad..name",
        "--json",
    ]));
    assert_eq!(error["code"], serde_json::json!("ERR_BRANCH_NAME_INVALID"));
    assert!(
        !sandbox
            .root
            .join(".forge")
            .join("worktrees")
            .join("wt-illegal")
            .exists(),
        "rejected create must leave no directory"
    );

    assert_text_failure(&sandbox.forge(&[
        "worktree",
        "create",
        "wt-illegal",
        "--branch",
        "bad..name",
    ]));
}

#[test]
fn status_unregistered_target_rejects_with_err_target_not_registered() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let error = parse_error_json(&sandbox.forge(&["worktree", "status", "ghost", "--json"]));
    assert_eq!(
        error["code"],
        serde_json::json!("ERR_TARGET_NOT_REGISTERED")
    );

    assert_text_failure(&sandbox.forge(&["worktree", "status", "ghost"]));
}

#[test]
fn list_outside_git_repository_rejects_with_err_not_a_git_repository() {
    let sandbox = TestSandbox::new();
    let no_repo = sandbox.root.join("no-repo");
    std::fs::create_dir_all(&no_repo).expect("mkdir no-repo");

    let error = parse_error_json(&forge_from(
        &no_repo,
        &sandbox,
        &["worktree", "list", "--json"],
    ));
    assert_eq!(error["code"], serde_json::json!("ERR_NOT_A_GIT_REPOSITORY"));

    assert_text_failure(&forge_from(&no_repo, &sandbox, &["worktree", "list"]));
}

#[cfg(unix)]
#[test]
fn symlink_worktrees_root_resolves_name_and_targets_across_commands() {
    let sandbox = TestSandbox::new();
    sandbox.init_repo();
    sandbox.commit_all("init");

    let real_root = sandbox.root.join("real-root");
    std::fs::create_dir_all(&real_root).expect("mkdir real-root");
    let link_root = sandbox.root.join("link-root");
    std::os::unix::fs::symlink(&real_root, &link_root).expect("symlink worktrees root");
    let link_arg = link_root.to_string_lossy().into_owned();
    let expected_path = real_root.join("wt-sym");

    let created = parse_create_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &link_arg,
        "create",
        "wt-sym",
        "--json",
    ]));
    assert_eq!(created["created"], serde_json::json!(true));
    assert_eq!(
        created["path"],
        serde_json::json!(expected_path.to_string_lossy())
    );

    let idempotent = parse_create_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &link_arg,
        "create",
        "wt-sym",
        "--json",
    ]));
    assert_eq!(idempotent["created"], serde_json::json!(false));

    let listed = parse_list_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &link_arg,
        "list",
        "--json",
    ]));
    let entry = listed
        .iter()
        .find(|item| item["path"] == serde_json::json!(expected_path.to_string_lossy()))
        .expect("wt-sym entry");
    assert_eq!(entry["name"], serde_json::json!("wt-sym"));

    let by_name = parse_status_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &link_arg,
        "status",
        "wt-sym",
        "--json",
    ]));
    assert_eq!(by_name["branch"], serde_json::json!("wt-sym"));

    let link_target = link_root.join("wt-sym").to_string_lossy().into_owned();
    let by_symlink_path =
        parse_status_json(&sandbox.forge(&["worktree", "status", &link_target, "--json"]));
    assert_eq!(by_symlink_path["branch"], serde_json::json!("wt-sym"));

    let removed = parse_remove_json(&sandbox.forge(&[
        "worktree",
        "--worktrees-root",
        &link_arg,
        "remove",
        "wt-sym",
        "--json",
    ]));
    assert_eq!(
        removed["path"],
        serde_json::json!(expected_path.to_string_lossy())
    );
}
