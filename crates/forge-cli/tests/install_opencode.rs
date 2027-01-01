mod cli_aux_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command};
use forge_agents::{EXPERTS, SKILLS};
use serde_json::Value;

const BEGIN_MARKER: &str = "/* forge-studio:managed-hook:begin";
const END_MARKER: &str = "forge-studio:managed-hook:end */";
const CONCURRENT_SCOPE_HINT: &str =
    "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。";
const JSONC_COMMENT_HINT: &str =
    "提示：若目标为手写 opencode.jsonc，写回时将以标准格式化 JSON 覆盖且不保留手写注释。";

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
fn assert_managed_hook_header(plugin_path: &Path) {
    let content = fs::read_to_string(plugin_path).expect("read plugins/forge.ts");
    let mut lines = content.lines();
    assert_eq!(lines.next(), Some(BEGIN_MARKER));
    let end_pos = content
        .find(END_MARKER)
        .expect("plugins/forge.ts must contain end marker");
    let json_slice = content[BEGIN_MARKER.len()..end_pos].trim();
    let header: Value = serde_json::from_str(json_slice).expect("valid managed hook header json");
    let exe = header["exe"].as_str().expect("header exe string");
    assert_ne!(exe, "");
    let hooks = header["hooks"].as_object().expect("header hooks object");
    assert_eq!(hooks.len(), 4);
    for key in ["pre-tool-use", "worker-start", "worker-stop", "stop"] {
        assert_eq!(hooks.get(key).and_then(Value::as_bool), Some(true));
    }
    assert!(content.contains("id: \"forge\""));
}

#[cfg(test)]
fn assert_opencode_mcp_entry(mcp_path: &Path) {
    let raw = fs::read_to_string(mcp_path).expect("read opencode.json(c)");
    let doc: Value = serde_json::from_str(&raw).expect("parse opencode.json(c)");
    let forge = &doc["mcp"]["forge"];
    assert_eq!(forge["type"].as_str(), Some("local"));
    let cmd = forge["command"]
        .as_array()
        .expect("mcp.forge.command array");
    assert_eq!(cmd.len(), 2);
    assert!(cmd[0].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(cmd[1].as_str(), Some("mcp"));
    assert!(
        forge
            .get("environment")
            .and_then(|env| env.get("FORGE_HOME"))
            .is_none(),
        "mcp.forge must not hardcode environment.FORGE_HOME"
    );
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

    let oc_dir = home.root.join(".config").join("opencode");
    let mcp_path = oc_dir.join("opencode.json");
    fs::create_dir_all(&oc_dir).expect("create .config/opencode");
    fs::write(
        &mcp_path,
        r#"{"provider":{"openai":{"options":{"baseURL":"https://api.example.com/v1"}}},"mcp":{"other":{"type":"local","command":["npx","-y","other-mcp"]}}}"#,
    )
    .expect("seed existing opencode.json");

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "opencode", "--scope", "user"],
    );
    assert_eq!(
        installed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let stdout = String::from_utf8_lossy(&installed.stdout);
    assert!(
        stdout.contains(CONCURRENT_SCOPE_HINT),
        "actual stdout: {stdout}"
    );
    assert!(
        stdout.contains(JSONC_COMMENT_HINT),
        "actual stdout: {stdout}"
    );

    assert_opencode_mcp_entry(&mcp_path);
    let mcp_after_install: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read opencode.json"))
            .expect("parse opencode.json");
    assert_eq!(
        mcp_after_install["provider"]["openai"]["options"]["baseURL"].as_str(),
        Some("https://api.example.com/v1")
    );
    assert_eq!(
        mcp_after_install["mcp"]["other"]["command"][0].as_str(),
        Some("npx")
    );

    let agents_md = oc_dir.join("AGENTS.md");
    assert!(agents_md.is_file(), "missing {}", agents_md.display());
    assert!(
        fs::read_to_string(&agents_md)
            .expect("read AGENTS.md")
            .contains("forge-studio")
    );

    assert_skills_and_experts_exist(&oc_dir);

    let plugin_path = oc_dir.join("plugins").join("forge.ts");
    assert!(plugin_path.is_file(), "missing {}", plugin_path.display());
    assert_managed_hook_header(&plugin_path);
    assert!(
        !project.root.join(".opencode").exists(),
        "user install must not touch project .opencode/"
    );

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "opencode", "--scope", "user"],
    );
    assert_eq!(
        removed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&removed.stderr)
    );

    let mcp_after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read opencode.json"))
            .expect("parse opencode.json");
    assert!(mcp_after_uninstall["mcp"].get("forge").is_none());
    assert_eq!(
        mcp_after_uninstall["provider"]["openai"]["options"]["baseURL"].as_str(),
        Some("https://api.example.com/v1")
    );
    assert_eq!(
        mcp_after_uninstall["mcp"]["other"]["command"][0].as_str(),
        Some("npx")
    );
    assert!(
        !agents_md.exists(),
        "AGENTS.md with only managed block must be removed"
    );
    assert!(!plugin_path.exists(), "plugins/forge.ts must be removed");
    assert_skills_and_experts_absent(&oc_dir);
}

#[test]
fn user_uninstall_preserves_existing_agents_md_content() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let oc_dir = home.root.join(".config").join("opencode");
    fs::create_dir_all(&oc_dir).expect("create .config/opencode");
    let agents_md = oc_dir.join("AGENTS.md");
    fs::write(&agents_md, "# My Custom Rules\n\nKeep this section.\n")
        .expect("seed user AGENTS.md");

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "opencode"],
    );
    assert_eq!(installed.status.code(), Some(0));

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "opencode"],
    );
    assert_eq!(removed.status.code(), Some(0));

    let remaining = fs::read_to_string(&agents_md).expect("user AGENTS.md preserved");
    assert!(remaining.contains("# My Custom Rules"));
    assert!(remaining.contains("Keep this section."));
    assert!(!remaining.contains("forge-studio"));
}

#[test]
fn project_install_and_uninstall_roundtrip_skips_agents_md() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "opencode", "--scope", "project"],
    );
    assert_eq!(
        installed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    let stdout = String::from_utf8_lossy(&installed.stdout);
    assert!(
        stdout.contains(CONCURRENT_SCOPE_HINT),
        "actual stdout: {stdout}"
    );
    assert!(
        stdout.contains(JSONC_COMMENT_HINT),
        "actual stdout: {stdout}"
    );

    let oc_dir = project.root.join(".opencode");
    let mcp_path = oc_dir.join("opencode.json");
    assert_opencode_mcp_entry(&mcp_path);
    assert!(
        !oc_dir.join("AGENTS.md").exists(),
        "project scope must not write .opencode/AGENTS.md"
    );
    assert!(
        !project.root.join("AGENTS.md").exists(),
        "project scope must not write root AGENTS.md"
    );

    assert_skills_and_experts_exist(&oc_dir);

    let plugin_path = oc_dir.join("plugins").join("forge.ts");
    assert!(plugin_path.is_file(), "missing {}", plugin_path.display());
    assert_managed_hook_header(&plugin_path);
    assert!(
        !home.root.join(".config").join("opencode").exists(),
        "project install must not touch user ~/.config/opencode/"
    );

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "opencode", "--scope", "project"],
    );
    assert_eq!(
        removed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&removed.stderr)
    );

    let mcp_after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&mcp_path).expect("read .opencode/opencode.json"))
            .expect("parse .opencode/opencode.json");
    assert!(mcp_after_uninstall["mcp"].get("forge").is_none());
    assert!(
        !plugin_path.exists(),
        ".opencode/plugins/forge.ts must be removed"
    );
    assert_skills_and_experts_absent(&oc_dir);
}

#[test]
fn project_jsonc_in_place_read_write_and_uninstall_roundtrip() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let oc_dir = project.root.join(".opencode");
    fs::create_dir_all(&oc_dir).expect("create .opencode");
    let jsonc_path = oc_dir.join("opencode.jsonc");
    let json_path = oc_dir.join("opencode.json");
    fs::write(
        &jsonc_path,
        r#"{
  // line comment
  "provider": {
    "openai": {
      /* block comment */
      "options": {
        "baseURL": "https://api.example.com/v1",
      },
    },
  },
  "mcp": {
    "other": {
      "type": "local",
      "command": ["npx", "-y", "other-mcp"],
    },
  },
}
"#,
    )
    .expect("seed opencode.jsonc");

    let installed = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "opencode", "--scope", "project"],
    );
    assert_eq!(
        installed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&installed.stderr)
    );
    assert!(jsonc_path.is_file());
    assert!(
        !json_path.exists(),
        "must update opencode.jsonc in-place without creating opencode.json"
    );
    assert_opencode_mcp_entry(&jsonc_path);

    let after_install: Value =
        serde_json::from_str(&fs::read_to_string(&jsonc_path).expect("read opencode.jsonc"))
            .expect("parse opencode.jsonc");
    assert_eq!(
        after_install["provider"]["openai"]["options"]["baseURL"].as_str(),
        Some("https://api.example.com/v1")
    );
    assert_eq!(
        after_install["mcp"]["other"]["command"][0].as_str(),
        Some("npx")
    );

    let removed = run_forge(
        &home.root,
        &project.root,
        &["uninstall", "--agent", "opencode", "--scope", "project"],
    );
    assert_eq!(
        removed.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(!json_path.exists());
    let after_uninstall: Value =
        serde_json::from_str(&fs::read_to_string(&jsonc_path).expect("read opencode.jsonc"))
            .expect("parse opencode.jsonc");
    assert!(after_uninstall["mcp"].get("forge").is_none());
    assert_eq!(
        after_uninstall["provider"]["openai"]["options"]["baseURL"].as_str(),
        Some("https://api.example.com/v1")
    );
    assert_eq!(
        after_uninstall["mcp"]["other"]["command"][0].as_str(),
        Some("npx")
    );
}

#[test]
fn install_refuses_unmanaged_plugin_without_overwriting() {
    let home = TestSandbox::new();
    let project = TestSandbox::new();

    let plugin_dir = project.root.join(".opencode").join("plugins");
    fs::create_dir_all(&plugin_dir).expect("create .opencode/plugins");
    let plugin_path = plugin_dir.join("forge.ts");
    let custom_content = "export default { id: \"custom\", setup: async () => {} };\n";
    fs::write(&plugin_path, custom_content).expect("write unmanaged forge.ts");

    let output = run_forge(
        &home.root,
        &project.root,
        &["install", "--agent", "opencode", "--scope", "project"],
    );
    assert_ne!(output.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(&plugin_path).expect("read plugins/forge.ts"),
        custom_content
    );
}
