mod cli_aux_support;

use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command, write_fake_claude};

#[cfg(test)]
fn output_strings(out: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[cfg(test)]
#[test]
fn root_help_exposes_forge_bin_name_without_legacy_prefix() {
    let sandbox = TestSandbox::new();
    let out = forge_command(&sandbox.root, None, None)
        .arg("--help")
        .output()
        .expect("run forge --help");
    assert_eq!(out.status.code(), Some(0));
    let (stdout, stderr) = output_strings(&out);
    let usage = stdout.lines().next().expect("usage line");
    assert!(
        usage.starts_with("Usage: forge ") || usage.starts_with("Usage: forge.exe "),
        "unexpected usage line: {usage}"
    );
    assert!(
        stdout.contains("打印 forge 版本号"),
        "actual stdout: {stdout}"
    );
    assert!(
        !stdout.contains("forge-cli"),
        "help must not expose legacy forge-cli name: {stdout}"
    );
    assert_eq!(stderr, "");
}

#[cfg(test)]
#[test]
fn version_prints_pkg_version_one_line_exits_zero() {
    let sandbox = TestSandbox::new();
    let out = forge_command(&sandbox.root, None, None)
        .arg("version")
        .output()
        .expect("run forge version");
    assert_eq!(out.status.code(), Some(0));
    let (stdout, stderr) = output_strings(&out);
    assert_eq!(stdout, format!("{}\n", env!("CARGO_PKG_VERSION")));
    let segments: Vec<&str> = stdout.trim_end().split('.').collect();
    assert_eq!(segments.len(), 3);
    for segment in segments {
        segment
            .parse::<u64>()
            .expect("version segment must be numeric");
    }
    assert_eq!(stderr, "");
}

#[cfg(test)]
#[test]
fn claude_missing_precheck_reports_error_exits_two() {
    let sandbox = TestSandbox::new();
    let out = forge_command(&sandbox.root, None, None)
        .arg("claude")
        .output()
        .expect("run forge claude with claude-free PATH");
    assert_eq!(out.status.code(), Some(2));
    let (stdout, stderr) = output_strings(&out);
    assert!(stderr.contains("claude"), "actual stderr: {stderr}");
    assert_eq!(stdout, "");
}

#[cfg(test)]
#[test]
fn claude_help_prints_own_usage_without_spawning_external() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let out = forge_command(&sandbox.root, Some(&result_file), None)
        .arg("claude")
        .arg("--help")
        .output()
        .expect("run forge claude --help");
    assert_eq!(out.status.code(), Some(0));
    let (stdout, stderr) = output_strings(&out);
    assert!(stdout.contains("--dir"), "actual stdout: {stdout}");
    assert!(
        stdout.contains("--no-skip-permissions"),
        "actual stdout: {stdout}"
    );
    assert_eq!(stderr, "");
    assert!(!result_file.exists(), "sentinel result file was created");
}
