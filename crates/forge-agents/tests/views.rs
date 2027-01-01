//! forge_agents::views 四个视图函数的集成测试：hook 与 mcp 视图在同一临时目录
//! 经共享夹具装盘后与读面逐字段相等（JSON 一律 Value 按值比较），
//! skill 与 expert 视图的文件清单、落点与 render_skill_files、render_expert 逐值一致，
//! 含 Codex 条件文件 agents/openai.yaml 与只读专家 sandbox_mode 两例；
//! 读盘或渲染失败进 ViewStatus::Unavailable 且原因带文件名前缀。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

use forge_agents::{
    Agent, AgentDefinition, ExpertFormat, FieldSpec, HookEntry, HookEntryView, HookFieldDoc,
    HooksShape, MCP_DESCRIPTION, MCP_DISPLAY_NAME, MCP_SERVICE_NAME, Scope, ViewStatus,
    entry_preview, expert_file, expert_view, external_hooks, hook_view,
    install::{
        McpRegistered, McpRegisteredEntry, mcp_registered, mcp_registration, uninstall_hook_entry,
    },
    installed_entries, mcp_view, render_expert, render_skill_files, skill_view,
};

mod common;
use common::{EAGER_TOOLS, drive};

fn hooks_file_of(agent: Agent, root: &Path) -> PathBuf {
    agent.definition().install.user.hooks_file.resolve(root)
}

fn mcp_file_of(agent: Agent, scope: Scope, root: &Path) -> PathBuf {
    let def = agent.definition();
    let layout = if scope == Scope::Project {
        def.install.project
    } else {
        def.install.user
    };
    layout
        .mcp_file
        .expect("文件形态的落点表应有 mcp_file 路径")
        .resolve(root)
}

const CONDITION_NOTE: &str =
    "正本 frontmatter 含 disable-model-invocation: true 时追加（仅 TOML 形态宿主）";

fn expert_canonical(tools: &str) -> String {
    let tools_line = if tools.is_empty() {
        String::new()
    } else {
        format!("\ntools: {tools}")
    };
    format!("---\nname: architect\ndescription: 架构专家。{tools_line}\n---\n正文。\n")
}

fn event_container<'a>(root: &'a Value, definition: &AgentDefinition) -> &'a Value {
    match definition.hook.install.shape {
        HooksShape::TopLevelKey(key) => &root[key],
        HooksShape::HooksKey | HooksShape::ManagedScript { .. } => &root["hooks"],
    }
}

fn collect_strings(value: &Value, key: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (name, item) in map {
                if name == key
                    && let Some(text) = item.as_str()
                {
                    out.push(text.to_owned());
                }
                collect_strings(item, key, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_strings(item, key, out);
            }
        }
        _ => {}
    }
}

fn expected_purpose(definition: &AgentDefinition, entry: HookEntry) -> &'static str {
    definition
        .hook
        .purposes
        .iter()
        .find(|(listed, _)| *listed == entry)
        .map_or("", |(_, text)| *text)
}

fn expected_field_docs(definition: &AgentDefinition, entry: HookEntry) -> Vec<HookFieldDoc> {
    let required_names: &[&str] = definition
        .hook
        .input
        .required
        .iter()
        .find(|(for_entry, _)| *for_entry == entry)
        .map_or(&[], |(_, names)| *names);
    let doc = |spec: &FieldSpec| HookFieldDoc {
        name: spec.name,
        display_name: spec.display_name,
        kind: spec.kind,
        required: required_names.contains(&spec.name),
    };
    let (mut required, optional): (Vec<_>, Vec<_>) = definition
        .hook
        .fields
        .iter()
        .map(doc)
        .partition(|doc| doc.required);
    required.extend(optional);
    required
}

struct EntryExpectation<'a> {
    definition: &'a AgentDefinition,
    entry: HookEntry,
    matcher: Option<&'static str>,
    exe: &'a Path,
    hooks_root: &'a Value,
    installed: bool,
}

fn assert_entry_view_matches_read_face(
    expected: &EntryExpectation<'_>,
    entry_view: &HookEntryView,
) {
    let EntryExpectation {
        definition,
        entry,
        matcher,
        exe,
        hooks_root,
        installed,
    } = expected;
    assert_eq!(entry_view.entry, *entry);
    assert_eq!(entry_view.matcher, *matcher);
    assert_eq!(
        entry_view.installed,
        Ok(*installed),
        "已装标注应与读面命中集合一致"
    );
    assert_eq!(entry_view.purpose, expected_purpose(definition, *entry));
    assert_eq!(
        entry_view.fields,
        expected_field_docs(definition, *entry),
        "字段说明与必填标注应与定义的 input.required 一致"
    );

    let read_preview: Value =
        serde_json::from_str(&entry_preview(definition, *entry, exe)).expect("读面片段应为 JSON");
    assert_eq!(
        serde_json::from_str::<Value>(&entry_view.preview).expect("视图片段应为 JSON"),
        read_preview,
        "视图片段与读面片段逐值相等"
    );
    let object = read_preview.as_object().expect("片段应为事件映射");
    assert_eq!(object.len(), 1, "片段应恰含事件一个键");
    let (event_key, fragment_value) = object.iter().next().expect("片段应有事件键");
    assert_eq!(
        entry_view.event_name, event_key,
        "事件名应与读面片段的事件键一致"
    );
    assert_eq!(
        fragment_value,
        &event_container(hooks_root, definition)[event_key.as_str()],
        "片段应与文件内该事件写入的值逐值相等"
    );

    let mut matchers = Vec::new();
    collect_strings(fragment_value, "matcher", &mut matchers);
    match matcher {
        Some(expected_matcher) => assert_eq!(
            matchers,
            vec![expected_matcher.to_owned()],
            "匹配器应与读面一致"
        ),
        None => assert!(matchers.is_empty(), "无匹配器时读面不应出现 matcher"),
    }

    let mut commands = Vec::new();
    collect_strings(fragment_value, "command", &mut commands);
    assert!(
        commands.contains(&entry_view.command),
        "命令应与读面片段写入的命令一致：{commands:?} vs {}",
        entry_view.command
    );
}

fn assert_hook_view_matches_agent_scope(agent: Agent, scope: Scope) {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let exe = home.path().join("bin").join("forge");
    drive(agent, scope, false, home.path(), project.path(), &exe);

    let definition = agent.definition();
    let root = if scope == Scope::Project {
        project.path()
    } else {
        home.path()
    };
    let file = definition.install.layout(scope).hooks_file.resolve(root);
    let installed = installed_entries(definition, &file).expect("读回应成功");
    let root: Value = serde_json::from_str(&fs::read_to_string(&file).expect("hooks 文件应存在"))
        .expect("应为合法 JSON");

    let view = hook_view(agent, &file, &exe);
    assert_eq!(view.status, ViewStatus::Ready);
    assert_eq!(view.hooks_file, file);
    assert_eq!(view.entries.len(), HookEntry::ALL.len());

    for (&entry, entry_view) in HookEntry::ALL.iter().zip(&view.entries) {
        if let Some(&(_, matcher, _)) = definition
            .hook
            .install
            .entries
            .iter()
            .find(|&&(_, _, listed)| listed == entry)
        {
            assert!(entry_view.supported, "{agent:?} 应支持 {entry:?}");
            let expected = EntryExpectation {
                definition,
                entry,
                matcher,
                exe: &exe,
                hooks_root: &root,
                installed: installed.contains(&entry),
            };
            assert_entry_view_matches_read_face(&expected, entry_view);
        } else {
            assert!(!entry_view.supported, "{agent:?} 不应支持 {entry:?}");
            assert_eq!(entry_view.entry, entry);
            assert_eq!(entry_view.event_name, entry.event_name());
            assert_eq!(entry_view.matcher, entry.matcher());
            assert_eq!(entry_view.command, "");
            assert_eq!(entry_view.preview, "");
            assert_eq!(entry_view.installed, Ok(false));
            assert_eq!(entry_view.purpose, entry.description());
            assert_eq!(entry_view.fields, Vec::new());
        }
    }

    drive(agent, scope, true, home.path(), project.path(), &exe);
    let view_after = hook_view(agent, &file, &exe);
    assert_eq!(view_after.status, ViewStatus::Ready);
    for entry_view in &view_after.entries {
        assert_eq!(entry_view.installed, Ok(false), "卸载后全部条目应未装");
    }
}

#[test]
fn hook_view_matches_read_face_in_same_tempdir() {
    for (agent, scope) in [
        (Agent::ClaudeCode, Scope::Project),
        (Agent::Codex, Scope::User),
        (Agent::Antigravity, Scope::User),
    ] {
        assert_hook_view_matches_agent_scope(agent, scope);
    }
}

#[test]
fn hook_view_reports_unavailable_with_filename_prefix_on_invalid_file() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::Codex;
    let file = hooks_file_of(agent, home.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    fs::write(&file, "{broken").expect("种入非法文件");

    let view = hook_view(agent, &file, &exe_of(&home));
    let reason = match &view.status {
        ViewStatus::Unavailable(reason) => reason,
        ViewStatus::Ready => panic!("非法文件应使视图不可用"),
    };
    assert!(
        reason.starts_with("hooks.json "),
        "原因应带文件名前缀：{reason}"
    );
    for entry_view in &view.entries {
        assert!(
            matches!(&entry_view.installed, Err(text) if text == reason),
            "每个条目的已装状态都应携带同一不可用原因"
        );
    }
}

fn exe_of(home: &TempDir) -> PathBuf {
    home.path().join("bin").join("forge")
}

#[test]
fn mcp_view_matches_read_face_for_each_file_form() {
    for (agent, scope, root_of) in [
        (Agent::ClaudeCode, Scope::Project, ProjectRoot::Project),
        (Agent::Antigravity, Scope::User, ProjectRoot::Home),
        (Agent::Codex, Scope::User, ProjectRoot::Home),
    ] {
        let home = TempDir::new().expect("临时 HOME");
        let project = TempDir::new().expect("临时项目");
        let root = match root_of {
            ProjectRoot::Home => home.path(),
            ProjectRoot::Project => project.path(),
        };
        let exe = exe_of(&home);
        drive(agent, scope, false, home.path(), project.path(), &exe);

        let view = mcp_view(
            agent,
            scope,
            home.path(),
            project.path(),
            Some(&exe),
            home.path(),
            EAGER_TOOLS,
        );
        assert_eq!(view.service_name, MCP_SERVICE_NAME);
        assert_eq!(view.display_name, MCP_DISPLAY_NAME);
        assert_eq!(view.description, MCP_DESCRIPTION);
        assert_eq!(view.scope, scope);
        assert_eq!(view.command, Some(format!("\"{}\" mcp", exe.display())));
        assert_eq!(
            view.registration,
            mcp_registration(agent, scope, root, Some(&exe), home.path(), EAGER_TOOLS),
            "登记描述应与读面逐字段相等"
        );
        assert_eq!(
            view.registered,
            Ok(mcp_registered(agent, scope, root, Some(&exe), home.path()).expect("读状态应成功")),
            "登记状态应与读面一致"
        );
        assert_eq!(view.status, ViewStatus::Ready);
        assert_eq!(
            view.registered,
            Ok(McpRegistered::Registered(McpRegisteredEntry {
                command: Some(exe.to_string_lossy().into_owned()),
                forge_home: None,
            })),
            "安装后应为已登记并带登记事实"
        );

        let file = mcp_file_of(agent, scope, root);
        if let Some(entry_text) = &view.registration.entry_text {
            if agent == Agent::Codex {
                let file_doc: toml_edit::DocumentMut = fs::read_to_string(&file)
                    .expect("config.toml 应存在")
                    .parse()
                    .expect("应为合法 TOML");
                let read_doc: toml_edit::DocumentMut =
                    entry_text.parse().expect("条目文本应为合法 TOML");
                assert_eq!(
                    file_doc["mcp_servers"]["forge"].to_string(),
                    read_doc["mcp_servers"]["forge"].to_string(),
                    "条目文本解析后应与文件内 forge 表段相等"
                );
            } else {
                let file_text = fs::read_to_string(&file).expect("落点文件应存在");
                let expected: Value =
                    serde_json::from_str(&file_text).expect("落点文件应为合法 JSON");
                assert_eq!(
                    serde_json::from_str::<Value>(entry_text).expect("条目文本应为合法 JSON"),
                    expected["mcpServers"]["forge"],
                    "条目文本解析后应与文件内 forge 条目按值相等"
                );
            }
        }

        drive(agent, scope, true, home.path(), project.path(), &exe);
        let view_after = mcp_view(
            agent,
            scope,
            home.path(),
            project.path(),
            Some(&exe),
            home.path(),
            EAGER_TOOLS,
        );
        assert_eq!(view_after.registered, Ok(McpRegistered::Absent));
        assert_eq!(view_after.status, ViewStatus::Ready);
    }
}

enum ProjectRoot {
    Home,
    Project,
}

#[test]
fn mcp_view_registry_form_matches_read_face_without_disk() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::ClaudeCode;
    let scope = Scope::User;
    let exe = exe_of(&home);

    let view = mcp_view(
        agent,
        scope,
        home.path(),
        home.path(),
        Some(&exe),
        home.path(),
        EAGER_TOOLS,
    );
    let registration = mcp_registration(
        agent,
        scope,
        home.path(),
        Some(&exe),
        home.path(),
        EAGER_TOOLS,
    );
    assert_eq!(view.registration, registration);
    assert!(view.registration.entry_text.is_none());
    assert!(
        view.registration
            .manual
            .as_ref()
            .is_some_and(|manual| manual
                .register
                .starts_with("claude mcp add --scope user forge")),
        "注册表形态应附手工登记命令"
    );
    assert_eq!(view.registered, Ok(McpRegistered::RegistryForm));
    assert_eq!(view.status, ViewStatus::Ready);
    assert!(!home.path().join(".claude").exists(), "注册表形态不落盘");
}

#[test]
fn mcp_view_folds_invalid_file_into_invalid_state_with_filename_prefix() {
    for (agent, broken, needle) in [
        (Agent::Antigravity, "{ not json", "JSON 解析失败"),
        (Agent::Codex, "[mcp_servers\ncommand = ", "TOML 解析失败"),
    ] {
        let home = TempDir::new().expect("临时 HOME");
        let project = TempDir::new().expect("临时项目");
        let file = mcp_file_of(agent, Scope::User, home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, broken).expect("种入非法文件");

        let view = mcp_view(
            agent,
            Scope::User,
            home.path(),
            project.path(),
            Some(&exe_of(&home)),
            home.path(),
            EAGER_TOOLS,
        );
        let name = file
            .file_name()
            .expect("落点应有文件名")
            .to_string_lossy()
            .to_string();
        assert_eq!(
            view.registered,
            Ok(mcp_registered(
                agent,
                Scope::User,
                home.path(),
                Some(&exe_of(&home)),
                home.path()
            )
            .expect("读状态应成功")),
            "登记状态应与读面一致"
        );
        assert!(
            matches!(&view.registered, Ok(McpRegistered::Invalid(reason))
                if reason.starts_with(&format!("{name} ")) && reason.contains(needle)),
            "非法文件应折叠为带文件名前缀的 Invalid：{:?}",
            view.registered
        );
        assert_eq!(
            view.status,
            ViewStatus::Ready,
            "Invalid 是读面状态，不是不可用"
        );
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            broken,
            "视图零写入"
        );
    }
}

#[test]
fn mcp_view_reports_unavailable_when_file_is_unreadable() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let agent = Agent::Antigravity;
    let file = mcp_file_of(agent, Scope::User, home.path());
    fs::create_dir_all(&file).expect("落点位置种入目录，使读盘失败");

    let view = mcp_view(
        agent,
        Scope::User,
        home.path(),
        project.path(),
        Some(&exe_of(&home)),
        home.path(),
        EAGER_TOOLS,
    );
    assert!(
        matches!(&view.status, ViewStatus::Unavailable(_)),
        "读盘失败应使视图不可用：{:?}",
        view.status
    );
    assert!(
        matches!(&view.registered, Err(reason) if !reason.is_empty()),
        "读盘失败原因应透传到登记状态：{:?}",
        view.registered
    );
}

#[test]
fn skill_view_files_match_render_skill_files_with_codex_conditional_yaml() {
    let home = TempDir::new().expect("临时 HOME");
    let disabled =
        "---\nname: grilling\ndescription: d\ndisable-model-invocation: true\n---\n正文。\n";
    for agent in [Agent::Codex, Agent::ClaudeCode, Agent::Antigravity] {
        let definition = agent.definition();
        let view = skill_view(definition, Scope::User, home.path(), "grilling", disabled);
        assert_eq!(view.status, ViewStatus::Ready);
        assert_eq!(
            view.target_dir,
            definition
                .install
                .layout(Scope::User)
                .skill_dir
                .resolve(home.path())
                .join("grilling")
        );

        let rendered = render_skill_files(definition, disabled).expect("渲染应成功");
        assert_eq!(view.files.len(), rendered.len(), "文件清单应与渲染一致");
        for (file_view, (path, text)) in view.files.iter().zip(rendered) {
            assert_eq!(
                file_view.rel_path,
                path.to_string_lossy().replace('\\', "/")
            );
            assert_eq!(
                file_view.text, text,
                "{} 文本应与渲染一致",
                file_view.rel_path
            );
        }

        if matches!(definition.install.expert, ExpertFormat::Toml(_)) {
            let yaml = &view.files[1];
            assert_eq!(yaml.rel_path, "agents/openai.yaml");
            assert_eq!(yaml.condition, Some(CONDITION_NOTE));
        }
        for file in &view.files {
            if file.rel_path == "SKILL.md" {
                assert_eq!(file.condition, None, "入口文件无条件说明");
            }
        }
    }

    let plain = "---\nname: to-spec\ndescription: d\n---\n正文。\n";
    let view = skill_view(
        Agent::Codex.definition(),
        Scope::User,
        home.path(),
        "to-spec",
        plain,
    );
    assert_eq!(
        view.files.len(),
        1,
        "无 disable-model-invocation 不产生条件文件"
    );
    assert_eq!(view.files[0].rel_path, "SKILL.md");
    assert_eq!(view.files[0].condition, None);
}

#[test]
fn skill_view_reports_unavailable_on_unrecognized_placeholder() {
    let home = TempDir::new().expect("临时 HOME");
    let view = skill_view(
        Agent::ClaudeCode.definition(),
        Scope::User,
        home.path(),
        "broken",
        "正本含 {{nope}}",
    );
    assert!(
        matches!(&view.status, ViewStatus::Unavailable(reason) if reason.contains("{{nope}}")),
        "渲染失败应折叠为不可用：{:?}",
        view.status
    );
    assert!(view.files.is_empty(), "不可用时无文件清单");
}

#[test]
fn expert_view_matches_render_expert_with_conditional_sandbox_mode() {
    let home = TempDir::new().expect("临时 HOME");
    let readonly = expert_canonical("read, grep");
    let writable = expert_canonical("read, write");
    for agent in [Agent::Codex, Agent::ClaudeCode, Agent::Antigravity] {
        let definition = agent.definition();
        for canonical in [readonly.as_str(), writable.as_str()] {
            let view = expert_view(definition, Scope::User, home.path(), "architect", canonical);
            assert_eq!(view.status, ViewStatus::Ready);
            assert_eq!(
                view.artifact_text,
                render_expert(definition, canonical).expect("渲染应成功"),
                "产物文本应与渲染一致"
            );
            assert_eq!(
                view.target_file,
                expert_file(
                    definition,
                    &definition.install.user.agents_dir.resolve(home.path()),
                    "architect"
                ),
                "落点文件应与 expert_file 一致"
            );
            let expected_kind = match definition.install.expert {
                ExpertFormat::Markdown(_) => "markdown",
                ExpertFormat::Toml(_) => "toml",
            };
            assert_eq!(view.artifact_kind, expected_kind);
            match &definition.install.expert {
                ExpertFormat::Markdown(rules) => {
                    assert_eq!(view.extra_fields, rules.extra_fields);
                    assert_eq!(view.sandbox_mode, None);
                }
                ExpertFormat::Toml(rules) => {
                    assert_eq!(view.extra_fields, []);
                    let is_readonly = !canonical.contains("write");
                    assert_eq!(
                        view.sandbox_mode,
                        is_readonly.then_some(rules.readonly_sandbox_mode),
                        "sandbox_mode 应按只读专家条件派生"
                    );
                }
            }
        }
        let note_expected = definition
            .install
            .expert_tool_map
            .entries
            .iter()
            .any(|(_, names)| names.is_empty());
        let view = expert_view(definition, Scope::User, home.path(), "architect", &readonly);
        assert_eq!(view.mcp_tool_note.is_some(), note_expected);
    }
}

#[test]
fn expert_view_reports_unavailable_on_malformed_frontmatter() {
    let home = TempDir::new().expect("临时 HOME");
    let view = expert_view(
        Agent::Codex.definition(),
        Scope::User,
        home.path(),
        "architect",
        "没有 frontmatter 的正文",
    );
    assert!(
        matches!(&view.status, ViewStatus::Unavailable(reason) if reason.contains("frontmatter")),
        "渲染失败应折叠为不可用：{:?}",
        view.status
    );
    assert!(view.artifact_text.is_empty(), "不可用时产物文本为空");
}

#[test]
fn skill_view_target_dir_follows_project_scope_layout() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let definition = Agent::Codex.definition();
    let canonical = "---\nname: to-spec\ndescription: d\n---\n正文。\n";

    let view = skill_view(
        definition,
        Scope::Project,
        project.path(),
        "to-spec",
        canonical,
    );
    assert_eq!(view.status, ViewStatus::Ready);
    assert_eq!(
        view.target_dir,
        definition
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(project.path())
            .join("to-spec"),
        "项目级口径的目标目录应为项目的技能目录"
    );
    assert_ne!(
        view.target_dir,
        skill_view(definition, Scope::User, home.path(), "to-spec", canonical).target_dir
    );
}

#[test]
fn expert_view_target_file_follows_project_scope_layout() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let definition = Agent::Codex.definition();
    let canonical = expert_canonical("");

    let view = expert_view(
        definition,
        Scope::Project,
        project.path(),
        "architect",
        &canonical,
    );
    assert_eq!(view.status, ViewStatus::Ready);
    assert_eq!(
        view.target_file,
        expert_file(
            definition,
            &definition
                .install
                .layout(Scope::Project)
                .agents_dir
                .resolve(project.path()),
            "architect"
        ),
        "项目级口径的目标文件应为项目的专家目录落点"
    );
    assert_ne!(
        view.target_file,
        expert_view(
            definition,
            Scope::User,
            home.path(),
            "architect",
            &canonical
        )
        .target_file
    );
}

#[test]
fn mcp_view_reports_stale_and_registered_facts() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let exe = exe_of(&home);
    let other_exe = home.path().join("other").join("forge");
    let agent = Agent::Codex;
    drive(agent, Scope::User, false, home.path(), project.path(), &exe);
    let entry = McpRegisteredEntry {
        command: Some(exe.to_string_lossy().into_owned()),
        forge_home: None,
    };

    let stale = mcp_view(
        agent,
        Scope::User,
        home.path(),
        project.path(),
        Some(&other_exe),
        project.path(),
        EAGER_TOOLS,
    );
    assert_eq!(stale.registered, Ok(McpRegistered::Stale(entry.clone())));

    let unlocated = mcp_view(
        agent,
        Scope::User,
        home.path(),
        project.path(),
        None,
        project.path(),
        EAGER_TOOLS,
    );
    assert_eq!(unlocated.registered, Ok(McpRegistered::Registered(entry)));
    assert_eq!(unlocated.command, None);
    assert_eq!(unlocated.registration.entry_text, None);
}

fn opencode_scope_root(scope: Scope, home: &TempDir, project: &TempDir) -> PathBuf {
    match scope {
        Scope::Project => project.path().to_path_buf(),
        Scope::User => home.path().to_path_buf(),
    }
}

fn assert_opencode_initial_view(agent: Agent, scope: Scope, root: &Path, file: &Path, exe: &Path) {
    assert!(file.ends_with("plugins/forge.ts"));
    let initial_view = hook_view(agent, file, exe);
    assert_eq!(initial_view.status, ViewStatus::Ready);
    assert_eq!(initial_view.hooks_file, file);
    assert_eq!(initial_view.entries.len(), HookEntry::ALL.len());
    for entry_view in &initial_view.entries {
        assert!(entry_view.supported);
        assert_eq!(entry_view.installed, Ok(false));
    }
    assert_eq!(
        external_hooks(agent, scope, root),
        Ok(Vec::new()),
        "未安装时 external_hooks 应返回空列表"
    );
}

fn assert_opencode_installed_view(
    agent: Agent,
    definition: &AgentDefinition,
    scope: Scope,
    root: &Path,
    file: &Path,
    exe: &Path,
) {
    assert!(file.exists());
    let installed_view = hook_view(agent, file, exe);
    assert_eq!(installed_view.status, ViewStatus::Ready);
    for (&entry, entry_view) in HookEntry::ALL.iter().zip(&installed_view.entries) {
        assert!(entry_view.supported);
        assert_eq!(entry_view.installed, Ok(true));
        let expected_preview: Value = serde_json::from_str(&entry_preview(definition, entry, exe))
            .expect("读面预览应为合法 JSON");
        let actual_preview: Value =
            serde_json::from_str(&entry_view.preview).expect("视图预览应为合法 JSON");
        assert_eq!(actual_preview, expected_preview);
    }
    assert_eq!(
        external_hooks(agent, scope, root),
        Ok(Vec::new()),
        "ManagedScript 形态的 external_hooks 应始终返回空列表"
    );
}

fn assert_opencode_partial_uninstall_view(agent: Agent, file: &Path, exe: &Path) {
    let partial_view = hook_view(agent, file, exe);
    assert_eq!(partial_view.status, ViewStatus::Ready);
    for entry_view in &partial_view.entries {
        assert_eq!(
            entry_view.installed,
            Ok(entry_view.entry != HookEntry::Stop),
            "部分卸载后视图应准确反映各条目状态"
        );
    }
}

fn assert_opencode_full_uninstall_view(
    agent: Agent,
    scope: Scope,
    root: &Path,
    file: &Path,
    exe: &Path,
) {
    assert!(!file.exists());
    let after_view = hook_view(agent, file, exe);
    assert_eq!(after_view.status, ViewStatus::Ready);
    for entry_view in &after_view.entries {
        assert_eq!(entry_view.installed, Ok(false));
    }
    assert_eq!(external_hooks(agent, scope, root), Ok(Vec::new()));
}

#[test]
fn opencode_hook_view_and_external_hooks_contract() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let exe = exe_of(&home);
    let agent = Agent::OpenCode;
    let definition = agent.definition();

    for scope in [Scope::User, Scope::Project] {
        let root = opencode_scope_root(scope, &home, &project);
        let file = definition.install.layout(scope).hooks_file.resolve(&root);
        assert_opencode_initial_view(agent, scope, &root, &file, &exe);

        drive(agent, scope, false, home.path(), project.path(), &exe);
        assert_opencode_installed_view(agent, definition, scope, &root, &file, &exe);

        uninstall_hook_entry(agent, scope, &root, HookEntry::Stop, &mut |_, _| {})
            .expect("单条卸载 Stop 应成功");
        assert_opencode_partial_uninstall_view(agent, &file, &exe);

        drive(agent, scope, true, home.path(), project.path(), &exe);
        assert_opencode_full_uninstall_view(agent, scope, &root, &file, &exe);
    }
}

#[test]
fn opencode_hook_view_reports_unavailable_on_malformed_script() {
    let project = TempDir::new().expect("临时项目");
    let exe = project.path().join("bin").join("forge");
    let agent = Agent::OpenCode;
    let file = agent
        .definition()
        .install
        .layout(Scope::Project)
        .hooks_file
        .resolve(project.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");

    for content in [
        "export default function userPlugin() {}\n",
        "/* forge-studio:managed-hook:begin\n{broken\nforge-studio:managed-hook:end */\n",
    ] {
        fs::write(&file, content).expect("写入异常脚本");
        let view = hook_view(agent, &file, &exe);
        let reason = match &view.status {
            ViewStatus::Unavailable(reason) => reason,
            ViewStatus::Ready => panic!("损坏或无标记脚本应使视图不可用"),
        };
        assert!(
            reason.starts_with("forge.ts "),
            "不可用原因应带文件名前缀：{reason}"
        );
        for entry_view in &view.entries {
            assert!(
                matches!(&entry_view.installed, Err(text) if text == reason),
                "每个条目的已装状态都应携带同一不可用原因"
            );
        }
        assert_eq!(
            external_hooks(agent, Scope::Project, project.path()),
            Ok(Vec::new()),
            "ManagedScript 形态的 external_hooks 不受文件损坏影响，应返回空列表"
        );
    }
}
