#![cfg(test)]

#[path = "../src/expert_probe.rs"]
mod expert_probe;

use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::ports::EnvProbe;
use forge_mcp::render::{ExpertProbe, ProbeContext};
use tempfile::tempdir;

use expert_probe::HostAgentDirProbe;

struct HomeProbe(Option<PathBuf>);

impl EnvProbe for HomeProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        if name != "USERPROFILE" {
            return None;
        }
        self.0
            .as_ref()
            .map(|home| home.to_string_lossy().into_owned())
    }

    fn path_exists(&self, _path: &Path) -> bool {
        false
    }

    fn cwd(&self) -> PathBuf {
        PathBuf::new()
    }
}

fn write_expert(dir: &Path, expert: &str, shape: ExpertShape) -> PathBuf {
    let path = match shape {
        ExpertShape::File(ext) => dir.join(format!("{expert}.{ext}")),
        ExpertShape::Nested(file) => dir.join(expert).join(file),
    };
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(&path, "expert").expect("write expert");
    path
}

#[derive(Clone, Copy)]
enum ExpertShape {
    File(&'static str),
    Nested(&'static str),
}

struct Case {
    session_id: &'static str,
    user_dir: fn(&Path) -> PathBuf,
    project_dir: fn(&Path) -> PathBuf,
    shape: ExpertShape,
}

const CASES: [Case; 3] = [
    Case {
        session_id: "claude-code:s1",
        user_dir: |root| root.join(".claude").join("agents"),
        project_dir: |root| root.join(".claude").join("agents"),
        shape: ExpertShape::File("md"),
    },
    Case {
        session_id: "agy:s2",
        user_dir: |root| root.join(".gemini").join("config").join("agents"),
        project_dir: |root| root.join(".agents").join("agents"),
        shape: ExpertShape::Nested("agent.md"),
    },
    Case {
        session_id: "codex:s3",
        user_dir: |root| root.join(".codex").join("agents"),
        project_dir: |root| root.join(".codex").join("agents"),
        shape: ExpertShape::File("toml"),
    },
];

#[test]
fn probe_finds_experts_in_user_level_dirs_for_all_hosts() {
    let home = tempdir().expect("home tempdir");
    let project = tempdir().expect("project tempdir");
    let probe = HostAgentDirProbe::from_env(&HomeProbe(Some(home.path().to_path_buf())));
    for case in &CASES {
        let expert = format!("u-{}", case.session_id.split(':').next().expect("prefix"));
        write_expert(&(case.user_dir)(home.path()), &expert, case.shape);
        let ctx = ProbeContext {
            session_id: case.session_id,
            project_root: Some(project.path()),
        };
        assert!(
            probe.is_installed(&expert, &ctx),
            "user-level miss for {}",
            case.session_id
        );
    }
}

#[test]
fn probe_finds_experts_in_project_level_dirs_for_all_hosts() {
    let home = tempdir().expect("home tempdir");
    let project = tempdir().expect("project tempdir");
    let probe = HostAgentDirProbe::from_env(&HomeProbe(Some(home.path().to_path_buf())));
    for case in &CASES {
        let expert = format!("p-{}", case.session_id.split(':').next().expect("prefix"));
        write_expert(&(case.project_dir)(project.path()), &expert, case.shape);
        let ctx = ProbeContext {
            session_id: case.session_id,
            project_root: Some(project.path()),
        };
        assert!(
            probe.is_installed(&expert, &ctx),
            "project-level miss for {}",
            case.session_id
        );
    }
}

#[test]
fn probe_returns_false_when_neither_level_has_the_file() {
    let home = tempdir().expect("home tempdir");
    let project = tempdir().expect("project tempdir");
    let probe = HostAgentDirProbe::from_env(&HomeProbe(Some(home.path().to_path_buf())));
    for case in &CASES {
        let ctx = ProbeContext {
            session_id: case.session_id,
            project_root: Some(project.path()),
        };
        assert!(
            !probe.is_installed("missing-expert", &ctx),
            "unexpected hit for {}",
            case.session_id
        );
    }
}

#[test]
fn probe_without_project_root_only_checks_user_level() {
    let home = tempdir().expect("home tempdir");
    let probe = HostAgentDirProbe::from_env(&HomeProbe(Some(home.path().to_path_buf())));
    for case in &CASES {
        let expert = "user-only";
        write_expert(&(case.user_dir)(home.path()), expert, case.shape);
        let ctx = ProbeContext {
            session_id: case.session_id,
            project_root: None,
        };
        assert!(probe.is_installed(expert, &ctx));
    }
}

#[test]
fn probe_ignores_dirs_of_other_hosts() {
    let home = tempdir().expect("home tempdir");
    let project = tempdir().expect("project tempdir");
    let probe = HostAgentDirProbe::from_env(&HomeProbe(Some(home.path().to_path_buf())));
    let claude = &CASES[0];
    write_expert(&(claude.user_dir)(home.path()), "cross", claude.shape);
    write_expert(&(claude.project_dir)(project.path()), "cross", claude.shape);
    for case in &CASES[1..] {
        let ctx = ProbeContext {
            session_id: case.session_id,
            project_root: Some(project.path()),
        };
        assert!(
            !probe.is_installed("cross", &ctx),
            "cross-host hit for {}",
            case.session_id
        );
    }
}
