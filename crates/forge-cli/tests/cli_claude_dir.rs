mod cli_aux_support;

use std::path::{Path, PathBuf};

use cli_aux_support::{TestSandbox, forge_cli_command, write_fake_claude};

#[cfg(test)]
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).expect("canonicalize path")
}

#[cfg(test)]
fn captured_cwd(result_file: &Path) -> String {
    let raw = std::fs::read_to_string(result_file).expect("read fake claude result file");
    raw.lines()
        .find_map(|line| line.strip_prefix("cwd=").map(str::to_string))
        .expect("fake claude must record cwd")
}

#[cfg(test)]
fn dir_file(path: &Path) -> PathBuf {
    let file = path.join("probe.txt");
    std::fs::write(&file, "x").expect("write probe file");
    file
}

#[test]
fn valid_dir_starts_claude_in_that_directory() {
    let sandbox = TestSandbox::new();
    let work = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .current_dir(&sandbox.root)
        .arg("claude")
        .arg("--dir")
        .arg(&work.root)
        .output()
        .expect("run forge-cli claude --dir");
    assert_eq!(out.status.code(), Some(0));
    let recorded = canonical(Path::new(&captured_cwd(&result_file)));
    assert_eq!(recorded, canonical(&work.root));
    assert_ne!(recorded, canonical(&sandbox.root));
}

#[test]
fn missing_dir_flag_inherits_current_directory() {
    let sandbox = TestSandbox::new();
    let cwd = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .current_dir(&cwd.root)
        .arg("claude")
        .output()
        .expect("run forge-cli claude");
    assert_eq!(out.status.code(), Some(0));
    let recorded = canonical(Path::new(&captured_cwd(&result_file)));
    assert_eq!(recorded, canonical(&cwd.root));
}

#[test]
fn invalid_dir_missing_path_reports_error_without_spawning() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let missing = sandbox.root.join("no-such-dir");
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .arg("claude")
        .arg("--dir")
        .arg(&missing)
        .output()
        .expect("run forge-cli claude with missing --dir");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("--dir"), "actual stderr: {stderr}");
    assert!(!result_file.exists(), "sentinel result file was created");
}

#[test]
fn invalid_dir_regular_file_reports_error_without_spawning() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let file = dir_file(&sandbox.root);
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .arg("claude")
        .arg("--dir")
        .arg(&file)
        .output()
        .expect("run forge-cli claude with file --dir");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        stderr.contains("--dir") && stderr.contains("目录"),
        "actual stderr: {stderr}"
    );
    assert!(!result_file.exists(), "sentinel result file was created");
}

#[test]
fn invalid_dir_empty_string_reports_error_without_spawning() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .arg("claude")
        .arg("--dir")
        .arg("")
        .output()
        .expect("run forge-cli claude with empty --dir");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("--dir"), "actual stderr: {stderr}");
    assert!(!result_file.exists(), "sentinel result file was created");
}

#[test]
fn invalid_dir_hyphen_value_reports_error_without_spawning() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let out = forge_cli_command(&sandbox.root, Some(&result_file), None)
        .arg("claude")
        .arg("--dir")
        .arg("-foo")
        .output()
        .expect("run forge-cli claude with hyphen --dir");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("--dir"), "actual stderr: {stderr}");
    assert!(!result_file.exists(), "sentinel result file was created");
}
