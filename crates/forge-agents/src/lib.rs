//! forge-agents 门面：对外只有一套 API，公开函数首参为 `Agent` 或 `&AgentDefinition`
//! （白名单：`RelPath::resolve`），调用方永不按应用名分支。

mod agents;
mod assets;
mod bundled;
pub mod capabilities;
mod definition;
mod digest;
mod envelope;
mod format;
mod hooks_config;
pub mod install;
mod layout;
mod normalize;
mod probe;
mod render;
pub mod views;

pub use assets::{
    AGY_BUILTIN_TABLE, CODEX_BUILTIN_TABLE, EXPERTS, OPENCODE_BUILTIN_TABLE, SKILLS, TENETS,
};
pub use bundled::{
    BuiltinEntry, BuiltinField, BuiltinFieldIssue, BuiltinGroup, BuiltinItem, BuiltinKind,
    BuiltinOrigin, BuiltinProbe, BuiltinProbeError, BuiltinSourceDefinition, BuiltinTable,
    BuiltinTableError, BuiltinVerification, PluginLayoutDefinition, parse_builtin_table,
    probe_builtin,
};
pub use capabilities::import::{
    ByteSource, CapabilitiesRoot, ForgeDirsRoot, HttpFetcher, ImportError, ImportOutcome,
    ImportPreview, ImportRequest, ImportSource, LocalFileFetcher, SourceShape, SystemTempRoot,
    TempRoot, adopt_external_expert, adopt_external_skill, entry_exists, import, preview_source,
};
pub use capabilities::{
    CapabilityError, CapabilityKind, CustomEntry, EntryStatus, StatusFacts, builtin_status,
    check_component, check_duplicates, status_of, validate_name, validate_rel_path,
};
pub use definition::{
    AGENTS, Agent, AgentDefinition, CallToolFields, ExpertFileLayout, ExpertToolMap, FieldKind,
    FieldSpec, HintScope, HookDefinition, HookEntry, HookEvent, HookInput, HookInstall, HooksShape,
    Identity, InstallDefinition, SessionParamMerge, ToolCallShape, ToolNames, WindowsHookShell,
    WorkerDetection, WorkerStartAssembly,
};
pub use digest::{file_digest, tree_digest};
pub use envelope::{HookOutcome, render};
pub use forge_infra::ports::CommandRunner;
pub use format::{
    DecisionTemplate, EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat, TomlRules,
};
pub use hooks_config::{Outcome, entry_preview, install, installed_entries, uninstall, validate};
pub use install::{EMIT_BACKUP_PREFIX, EMIT_MCP_SKIP_PREFIX, SERVICE};
pub use layout::{DuplicatePolicy, Layout, McpConfig, RelPath, Scope};
pub use normalize::{
    EntryKind, NormalizeError, NormalizedInput, SessionCtx, StopInput, ToolCall, normalize,
};
pub use probe::{agents_dir, is_expert_file_installed};
pub use render::{
    MARKER, RenderError, expert_file, expert_mcp_allowlist, marker_for, render_expert,
    render_expert_tools, render_method_text, render_skill_files,
};
pub use views::{
    ExpertView, ExternalHook, ExternalMcp, HookEntryView, HookFieldDoc, HookView, MCP_DESCRIPTION,
    MCP_DISPLAY_NAME, MCP_SERVICE_NAME, McpManualCommands, McpRegistered, McpRegisteredEntry,
    McpRegistration, McpTarget, McpView, SkillFileView, SkillView, ViewStatus, expert_view,
    external_hooks, external_mcps, hook_view, mcp_view, skill_view,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};

    use serde_json::Value;

    use super::*;

    #[test]
    fn public_fns_first_param_is_definition() {
        type SkillFiles = BTreeMap<PathBuf, String>;
        let _: fn(&AgentDefinition, &Path, &Path) -> Result<Outcome, io::Error> = install;
        let _: fn(&AgentDefinition, &Path) -> Result<Outcome, io::Error> = uninstall;
        let _: fn(&AgentDefinition, &Path) -> Result<(), io::Error> = validate;
        let _: fn(&AgentDefinition, EntryKind, &HookOutcome) -> Option<Value> = render;
        let _: fn(&AgentDefinition, EntryKind, &str) -> Result<NormalizedInput, NormalizeError> =
            normalize;
        let _: fn(&AgentDefinition, Scope, &Path) -> PathBuf = agents_dir;
        let _: fn(&AgentDefinition, &Path, &str) -> bool = is_expert_file_installed;
        let _: fn(Agent, CapabilityKind, Scope, &Path, &str) -> EntryStatus = builtin_status;
        let _: fn(&AgentDefinition, &str) -> Result<String, RenderError> = render_expert;
        let _: fn(&AgentDefinition, &[&str]) -> Result<Option<String>, RenderError> =
            render_expert_tools;
        let _: fn(&AgentDefinition, &str) -> Result<SkillFiles, RenderError> = render_skill_files;
        let _: fn(&AgentDefinition, &str) -> Result<String, RenderError> = render_method_text;
        let _: fn(&AgentDefinition, &Path, &str) -> PathBuf = expert_file;
        let _: fn(&AgentDefinition, &Path, &str) -> Option<Vec<String>> = expert_mcp_allowlist;
        let _: fn(&AgentDefinition) -> &'static str = marker_for;
        let _: fn(&RelPath, &Path) -> PathBuf = RelPath::resolve;
        let _: fn(&AgentDefinition, Scope, &Path, &str, &str) -> SkillView = skill_view;
        let _: fn(&AgentDefinition, Scope, &Path, &str, &str) -> ExpertView = expert_view;
        let _: fn(Agent, &Path, &Path) -> HookView = hook_view;
        #[expect(clippy::type_complexity, reason = "签名级再导出断言须写全参数列表")]
        let _: fn(Agent, Scope, &Path, &Path, Option<&Path>, &Path, &[&str]) -> McpView = mcp_view;
        let _: fn(Agent, Scope, &Path) -> Result<Vec<ExternalHook>, String> = external_hooks;
        let _: fn(Agent, Scope, &Path) -> Result<Vec<ExternalMcp>, String> = external_mcps;
    }

    #[test]
    fn lookup_helpers_first_param_pins() {
        let _: fn(Agent) -> &'static AgentDefinition = Agent::definition;
    }

    #[test]
    fn interpreter_sources_are_app_variant_free() {
        for name in scanned_source_files() {
            let text = std::fs::read_to_string(&name).expect("源文件应可读");
            let cleaned = strip_strings_comments_and_test_mods(&text);
            for variant in ["ClaudeCode", "Antigravity", "Codex", "Pi", "OpenCode"] {
                assert!(
                    !contains_identifier_word(&cleaned, variant),
                    "{} 不应出现应用变体名 {variant}（字符串字面量与 cfg(test) 内除外）",
                    name.display()
                );
            }
        }
    }

    #[test]
    fn identifier_word_match_avoids_substrings() {
        assert!(!contains_identifier_word("Pipe", "Pi"));
        assert!(!contains_identifier_word("Pid", "Pi"));
        assert!(!contains_identifier_word("Pi_2", "Pi"));
        assert!(contains_identifier_word("Pi", "Pi"));
        assert!(contains_identifier_word("Agent::Pi", "Pi"));
        assert!(contains_identifier_word("Pipe Agent::Pi,", "Pi"));
    }

    fn contains_identifier_word(text: &str, word: &str) -> bool {
        let bytes = text.as_bytes();
        let mut start = 0;
        while let Some(offset) = text[start..].find(word) {
            let idx = start + offset;
            let end = idx + word.len();
            let left_ok = idx == 0 || !is_ident_byte(bytes[idx - 1]);
            let right_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
            if left_ok && right_ok {
                return true;
            }
            start = idx + 1;
        }
        false
    }

    fn is_ident_byte(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || byte == b'_'
    }

    fn scanned_source_files() -> Vec<PathBuf> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs(&src, &mut files);
        files.retain(|path| {
            let path = path.to_string_lossy().replace('\\', "/");
            !path.contains("/agents/") && !path.ends_with("definition.rs")
        });
        let expected = [
            "lib.rs",
            "assets.rs",
            "bundled.rs",
            "block.rs",
            "digests.rs",
            "digest.rs",
            "manifest.rs",
            "naming.rs",
            "envelope.rs",
            "expert.rs",
            "format.rs",
            "hooks.rs",
            "hooks_config.rs",
            "import.rs",
            "mod.rs",
            "layout.rs",
            "mcp_read.rs",
            "mcpjson.rs",
            "mcptoml.rs",
            "normalize.rs",
            "permissions.rs",
            "probe.rs",
            "registry.rs",
            "render.rs",
            "skill.rs",
            "views.rs",
        ];
        for name in expected {
            assert!(
                files
                    .iter()
                    .any(|path| { path.file_name().and_then(|n| n.to_str()) == Some(name) }),
                "扫描清单应包含 {name}"
            );
        }
        for path in &files {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            assert!(
                expected.contains(&file_name),
                "扫描发现未登记的源文件 {file_name}——新增内部文件须登记进扫描清单"
            );
        }
        files
    }

    fn collect_rs(dir: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("src 目录应存在") {
            let path = entry.expect("目录项应可读").path();
            if path.is_dir() {
                collect_rs(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }

    fn strip_strings_comments_and_test_mods(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
        let mut rest = 0;
        while rest < bytes.len() {
            if let Some(end) = test_mod_end(bytes, rest) {
                rest = end;
                out.extend_from_slice(b" ");
                continue;
            }
            let (next, keep) = scan_next(bytes, rest);
            if keep {
                out.push(bytes[rest]);
            }
            rest = next;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn scan_next(bytes: &[u8], at: usize) -> (usize, bool) {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            (line_comment_end(bytes, at), false)
        } else if rest.starts_with(b"/*") {
            (block_comment_end(bytes, at), false)
        } else if rest[0] == b'"' {
            (quoted_end(bytes, at), false)
        } else if rest[0] == b'\'' {
            match char_literal_end(bytes, at) {
                Some(end) => (end, false),
                None => (at + 1, true),
            }
        } else {
            (at + 1, true)
        }
    }

    fn line_comment_end(bytes: &[u8], at: usize) -> usize {
        match bytes[at..].iter().position(|byte| *byte == b'\n') {
            Some(offset) => at + offset,
            None => bytes.len(),
        }
    }

    fn block_comment_end(bytes: &[u8], at: usize) -> usize {
        match bytes[at + 2..]
            .windows(2)
            .position(|window| window == b"*/")
        {
            Some(offset) => at + 2 + offset + 2,
            None => bytes.len(),
        }
    }

    fn quoted_end(bytes: &[u8], at: usize) -> usize {
        let mut probe = at + 1;
        while probe < bytes.len() {
            if bytes[probe] == b'\\' {
                probe += 2;
            } else if bytes[probe] == b'"' {
                return probe + 1;
            } else {
                probe += 1;
            }
        }
        bytes.len()
    }

    fn char_literal_end(bytes: &[u8], at: usize) -> Option<usize> {
        if bytes.get(at + 1) == Some(&b'\\') {
            return if bytes.get(at + 3) == Some(&b'\'') {
                Some(at + 4)
            } else {
                None
            };
        }
        if bytes.get(at + 2) == Some(&b'\'') {
            return Some(at + 3);
        }
        None
    }

    fn test_mod_end(bytes: &[u8], at: usize) -> Option<usize> {
        if !bytes[at..].starts_with(b"#[cfg(test)]") {
            return None;
        }
        let after_attr = skip_blank(bytes, at + b"#[cfg(test)]".len());
        if !bytes[after_attr..].starts_with(b"mod") {
            return None;
        }
        matching_brace_end(bytes, after_attr + 3)
    }

    fn skip_blank(bytes: &[u8], mut at: usize) -> usize {
        while at < bytes.len() {
            if bytes[at..].starts_with(b"//") {
                at = line_comment_end(bytes, at);
            } else if bytes[at].is_ascii_whitespace() {
                at += 1;
            } else {
                return at;
            }
        }
        at
    }

    fn matching_brace_end(bytes: &[u8], after_mod: usize) -> Option<usize> {
        let mut rest = skip_blank(bytes, after_mod);
        while rest < bytes.len() && (bytes[rest].is_ascii_alphanumeric() || bytes[rest] == b'_') {
            rest += 1;
        }
        let rest = skip_blank(bytes, rest);
        if bytes.get(rest) != Some(&b'{') {
            return None;
        }
        let mut rest = rest + 1;
        let mut depth = 1usize;
        while rest < bytes.len() {
            if bytes[rest..].starts_with(b"//") {
                rest = line_comment_end(bytes, rest);
            } else if bytes[rest..].starts_with(b"/*") {
                rest = block_comment_end(bytes, rest);
            } else if bytes[rest] == b'"' {
                rest = quoted_end(bytes, rest);
            } else if bytes[rest] == b'\'' {
                match char_literal_end(bytes, rest) {
                    Some(end) => rest = end,
                    None => rest += 1,
                }
            } else {
                match brace_step(depth, bytes[rest]) {
                    Some(new_depth) => depth = new_depth,
                    None => return Some(rest + 1),
                }
                rest += 1;
            }
        }
        None
    }

    fn brace_step(depth: usize, byte: u8) -> Option<usize> {
        if byte == b'{' {
            Some(depth + 1)
        } else if byte == b'}' {
            if depth == 1 { None } else { Some(depth - 1) }
        } else {
            Some(depth)
        }
    }
}
