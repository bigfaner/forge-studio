mod cli_aux_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command};
use forge_agents::{EXPERTS, SKILLS};
use serde_json::Value;

const BEGIN_MARKER: &str = "/* forge-studio:managed-hook:begin";
const END_MARKER: &str = "forge-studio:managed-hook:end */";
const ALWAYS_HINT: &str =
    "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。";
const PROJECT_TRUST_HINT: &str = "提示：Pi 对未受信任项目的 .pi/ 扩展与配置默认不自动生效，请在项目目录执行 pi --approve 或在 Pi 交互界面确认项目信任。";

#[cfg(test)]
fn run_forge(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = forge_command(home, None, None);
    cmd.current_dir(cwd);
    cmd.env("USERPROFILE", home)
        .env("HOME", home)
        .env("FORGE_HOME", home.join(".forge-home"));
    cmd.args(args);
    cmd.output().expect("execute forge command")
}

#[cfg(test)]
fn skill_paths(skills_root: &Path) -> Vec<PathBuf> {
    SKILLS
        .iter()
        .map(|(name, _)| skills_root.join(name).join("SKILL.md"))
        .collect()
}

#[cfg(test)]
fn expert_paths(agents_root: &Path) -> Vec<PathBuf> {
    EXPERTS
        .iter()
        .map(|(name, _)| agents_root.join(format!("{name}.md")))
        .collect()
}

#[cfg(test)]
fn assert_managed_hook_header(extension_path: &Path) {
    let content = fs::read_to_string(extension_path).expect("read forge.ts");
    let mut lines = content.lines();
    assert_eq!(lines.next(), Some(BEGIN_MARKER));
    let end_pos = content
        .find(END_MARKER)
        .expect("forge.ts must contain end marker");
    let json_slice = content[BEGIN_MARKER.len()..end_pos].trim();
    let header: Value = serde_json::from_str(json_slice).expect("valid managed hook header json");
    let exe = header["exe"].as_str().expect("header exe string");
    assert_ne!(exe, "");
    let hooks = header["hooks"].as_object().expect("header hooks object");
    assert_eq!(hooks.len(), 4);
    for key in ["pre-tool-use", "worker-start", "worker-stop", "stop"] {
        assert_eq!(hooks.get(key).and_then(Value::as_bool), Some(true));
    }
}

#[cfg(test)]
fn assert_direct_mcp_entry(mcp_path: &Path) {
    let raw = fs::read_to_string(mcp_path).expect("read mcp.json");
    let doc: Value = serde_json::from_str(&raw).expect("parse mcp.json");
    let forge = &doc["mcpServers"]["forge"];
    assert_eq!(forge["exposure"].as_str(), Some("direct"));
    assert_eq!(forge["args"], serde_json::json!(["mcp"]));
    assert!(forge["command"].as_str().is_some_and(|cmd| !cmd.is_empty()));
}

#[cfg(test)]
fn assert_skills_and_experts_exist(root: &Path) {
    for path in skill_paths(&root.join("skills")) {
        assert!(path.is_file(), "missing skill {}", path.display());
    }
    for path in expert_paths(&root.join("agents")) {
        assert!(path.is_file(), "missing expert {}", path.display());
    }
}

#[cfg(test)]
fn assert_skills_and_experts_absent(root: &Path) {
    for path in skill_paths(&root.join("skills")) {
        assert!(!path.exists(), "skill must be removed: {}", path.display());
    }
    for path in expert_paths(&root.join("agents")) {
        assert!(!path.exists(), "expert must be removed: {}", path.display());
    }
}

#[test]
fn user_install_and_uninstall_roundtrip() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let pi_agent_dir = home.root.join(".pi").join("agent");
    let mcp_path = pi_agent_dir.join("mcp.json");
    fs::create_dir_all(&pi_agent_dir).expect("create .pi/agent");
    fs::write(
        &mcp_path,
        r#"{"mcpServers":{"other":{"command":"npx","args":["-y","other-mcp"]}}}"#,
    )
    .expect("seed existing mcp.json");

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "pi", "--scope", "user"],
    );
    assert_eq!(
        installed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let stdout = String::from_utf8_lossy(&installed.stdout);
    assert!(stdout.contains(ALWAYS_HINT), "actual stdout: {stdout}");
    assert!(
        !stdout.contains(PROJECT_TRUST_HINT),
        "user scope must not emit project trust hint: {stdout}"
    );

    assert_direct_mcp_entry(&mcp_path);
    let mcp_after_install: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read mcp.json"))
            .expect("parse mcp.json");
    assert_eq!(
        mcp_after_install["mcpServers"]["other"]["command"].as_str(),
        Some("npx")
    );

    let agents_md = pi_agent_dir.join("AGENTS.md");
    assert!(agents_md.is_file(), "missing {}", agents_md.display());
    assert!(
        fs::read_to_string(&agents_md)
            .expect("read AGENTS.md")
            .contains("forge-studio")
    );

    assert_skills_and_experts_exist(&pi_agent_dir);

    let extension_path = pi_agent_dir.join("extensions").join("forge.ts");
    assert!(
        extension_path.is_file(),
        "missing {}",
        extension_path.display()
    );
    assert_managed_hook_header(&extension_path);
    assert!(
        !project.root.join(".pi").exists(),
        "user install must not touch project .pi/"
    );

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "pi", "--scope", "user"],
    );
    assert_eq!(
        removed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&removed.stderr)
    );

    let mcp_after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read mcp.json"))
            .expect("parse mcp.json");
    assert!(mcp_after_uninstall["mcpServers"].get("forge").is_none());
    assert_eq!(
        mcp_after_uninstall["mcpServers"]["other"]["command"].as_str(),
        Some("npx")
    );
    assert!(
        !agents_md.exists(),
        "AGENTS.md with only managed block must be removed"
    );
    assert!(
        !extension_path.exists(),
        "extensions/forge.ts must be removed"
    );
    assert_skills_and_experts_absent(&pi_agent_dir);
}

#[test]
fn user_uninstall_preserves_existing_agents_md_content() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let pi_agent_dir = home.root.join(".pi").join("agent");
    fs::create_dir_all(&pi_agent_dir).expect("create .pi/agent");
    let agents_md = pi_agent_dir.join("AGENTS.md");
    fs::write(&agents_md, "# My Custom Rules\n\nKeep this section.\n")
        .expect("seed user AGENTS.md");

    let installed = run_forge(&home.root, &project.root, &["install", "--agent", "pi"]);
    assert_eq!(installed.status.code(), Some(0));

    let removed = run_forge(&home.root, &project.root, &["uninstall", "--agent", "pi"]);
    assert_eq!(removed.status.code(), Some(0));

    let remaining = fs::read_to_string(&agents_md).expect("user AGENTS.md preserved");
    assert!(remaining.contains("# My Custom Rules"));
    assert!(remaining.contains("Keep this section."));
    assert!(!remaining.contains("forge-studio"));
}

#[test]
fn project_install_and_uninstall_roundtrip_emits_trust_hint_and_skips_agents_md() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "pi", "--scope", "project"],
    );
    assert_eq!(
        installed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let stdout = String::from_utf8_lossy(&installed.stdout);
    assert!(stdout.contains(ALWAYS_HINT), "actual stdout: {stdout}");
    assert!(
        stdout.contains(PROJECT_TRUST_HINT),
        "project scope must emit trust hint: {stdout}"
    );

    let pi_dir = project.root.join(".pi");
    let mcp_path = pi_dir.join("mcp.json");
    assert_direct_mcp_entry(&mcp_path);
    assert!(
        !pi_dir.join("AGENTS.md").exists(),
        "project scope must not write .pi/AGENTS.md"
    );
    assert!(
        !project.root.join("AGENTS.md").exists(),
        "project scope must not write root AGENTS.md"
    );

    for path in skill_paths(&pi_dir.join("skills")) {
        assert!(path.is_file(), "missing skill {}", path.display());
    }
    for path in expert_paths(&pi_dir.join("agents")) {
        assert!(path.is_file(), "missing expert {}", path.display());
    }

    let extension_path = pi_dir.join("extensions").join("forge.ts");
    assert!(
        extension_path.is_file(),
        "missing {}",
        extension_path.display()
    );
    assert_managed_hook_header(&extension_path);
    assert!(
        !home.root.join(".pi").exists(),
        "project install must not touch user ~/.pi/"
    );

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "pi", "--scope", "project"],
    );
    assert_eq!(
        removed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&removed.stderr)
    );

    let mcp_after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read .pi/mcp.json"))
            .expect("parse .pi/mcp.json");
    assert!(mcp_after_uninstall["mcpServers"].get("forge").is_none());
    assert!(
        !extension_path.exists(),
        ".pi/extensions/forge.ts must be removed"
    );
    for path in skill_paths(&pi_dir.join("skills")) {
        assert!(!path.exists(), "skill must be removed: {}", path.display());
    }
    for path in expert_paths(&pi_dir.join("agents")) {
        assert!(!path.exists(), "expert must be removed: {}", path.display());
    }
}

#[test]
fn install_refuses_unmanaged_extension_without_overwriting() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let ext_dir = project.root.join(".pi").join("extensions");
    fs::create_dir_all(&ext_dir).expect("create .pi/extensions");
    let extension_path = ext_dir.join("forge.ts");
    let custom_content = "export default function custom() {}\n";
    fs::write(&extension_path, custom_content).expect("write unmanaged forge.ts");

    let output = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "pi", "--scope", "project"],
    );
    assert_ne!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&extension_path).expect("read forge.ts"),
        custom_content
    );
}
