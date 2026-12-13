mod cli_aux_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command};

#[cfg(test)]
fn run(cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = forge_command(cwd, None, None);
    cmd.current_dir(cwd);
    cmd.env("USERPROFILE", cwd).env("HOME", cwd);
    cmd.args(args);
    cmd.output().expect("forge install/uninstall run")
}

#[cfg(test)]
fn project_targets(project: &Path) -> Vec<PathBuf> {
    vec![
        project.join(".agents").join("mcp_config.json"),
        project
            .join(".agents")
            .join("skills")
            .join("grilling")
            .join("SKILL.md"),
        project
            .join(".agents")
            .join("agents")
            .join("architect")
            .join("agent.md"),
    ]
}

#[test]
fn install_then_uninstall_subcommand_removes_project_targets() {
    let sandbox = TestSandbox::new();
    let installed = run(
        &sandbox.root,
        &["install", "--agent", "agy", "--scope", "project"],
    );
    assert_eq!(installed.status.code(), Some(0));

    for target in project_targets(&sandbox.root) {
        assert!(
            target.is_file(),
            "missing after install: {}",
            target.display()
        );
    }

    let removed = run(
        &sandbox.root,
        &["uninstall", "--agent", "agy", "--scope", "project"],
    );
    assert_eq!(removed.status.code(), Some(0));
    let mut targets = project_targets(&sandbox.root);
    let mcp_config = targets.remove(0);
    for target in targets {
        assert!(
            !target.exists(),
            "must be removed by uninstall: {}",
            target.display()
        );
    }
    let text = std::fs::read_to_string(&mcp_config).expect("uninstall keeps the config file");
    assert!(
        !text.contains("\"forge\""),
        "forge entry must be removed: {text}"
    );
}

#[test]
fn uninstall_flag_is_rejected_on_install() {
    let sandbox = TestSandbox::new();
    let out = run(&sandbox.root, &["install", "--agent", "agy", "--uninstall"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!sandbox.root.join(".agents").exists());
}

#[test]
fn root_help_lists_install_and_uninstall_separately() {
    let sandbox = TestSandbox::new();
    let out = run(&sandbox.root, &["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("uninstall"), "actual: {stdout}");
}
