//! forge_agents::hooks_config 两个读面的集成测试：tempdir 经 install::run 写入后读回，
//! 条目集合与预览片段和文件内容逐值相等，组包裹与直接数组两种形状都覆盖；
//! 缺失与空文件放行、非法文件报带文件名前缀的 InvalidData，全程不写盘，
//! 替身命令执行器拒绝执行证明读面不发起外部命令。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::TempDir;

use forge_agents::{
    Agent, HookEntry, HooksShape, Outcome, Scope, entry_preview, install,
    install::{install_hook_entry, uninstall_hook_entry},
    installed_entries, uninstall, validate,
};

mod common;
use common::drive;

fn hooks_file_of(agent: Agent, root: &Path) -> PathBuf {
    agent.definition().install.user.hooks_file.resolve(root)
}

fn defined_entries(agent: Agent) -> Vec<HookEntry> {
    agent
        .definition()
        .hook
        .install
        .entries
        .iter()
        .map(|(_, _, entry)| *entry)
        .collect()
}

fn parse_json(file: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(file).expect("落点文件应存在")).expect("应为合法 JSON")
}

fn event_container(root: &Value, agent: Agent) -> &Value {
    match agent.definition().hook.install.shape {
        HooksShape::TopLevelKey(key) => &root[key],
        HooksShape::HooksKey | HooksShape::ManagedScript { .. } => &root["hooks"],
    }
}

fn file_bytes(file: &Path) -> Option<Vec<u8>> {
    fs::read(file).ok()
}

fn expect_invalid(err: &io::Error, file: &Path, needle: &str) {
    assert_eq!(err.kind(), io::ErrorKind::InvalidData, "错误类别应一致");
    let name = file.file_name().expect("落点应有文件名").to_string_lossy();
    let message = err.to_string();
    assert!(
        message.starts_with(&format!("{name} ")),
        "错误应带文件名前缀：{message}"
    );
    assert!(message.contains(needle), "错误应说明原因：{message}");
}

#[test]
fn installed_entries_and_preview_match_installed_file_for_both_shapes() {
    for agent in [Agent::Codex, Agent::Antigravity] {
        let home = TempDir::new().expect("临时 HOME");
        let project = TempDir::new().expect("临时项目");
        let exe = home.path().join("bin").join("forge");
        drive(agent, Scope::User, false, home.path(), project.path(), &exe);

        let file = hooks_file_of(agent, home.path());
        let before = file_bytes(&file).expect("hooks 文件应存在");
        let definition = agent.definition();

        let installed = installed_entries(definition, &file).expect("读回应成功");
        assert_eq!(
            installed,
            defined_entries(agent),
            "安装后全部定义条目都应命中"
        );

        let root = parse_json(&file);
        for (_, _, entry) in definition.hook.install.entries {
            let fragment: Value = serde_json::from_str(&entry_preview(definition, *entry, &exe))
                .expect("片段应为 JSON");
            let object = fragment.as_object().expect("片段应为事件映射");
            assert_eq!(object.len(), 1, "片段应恰含事件一个键");
            let (event_key, fragment_value) = object.iter().next().expect("片段应有事件键");
            assert_eq!(
                fragment_value,
                &event_container(&root, agent)[event_key.as_str()],
                "片段应与文件内该事件写入的值逐值相等"
            );
        }

        assert_eq!(
            file_bytes(&file).as_deref(),
            Some(before.as_slice()),
            "读面全程不写盘"
        );

        drive(agent, Scope::User, true, home.path(), project.path(), &exe);
        let after = installed_entries(definition, &file).expect("卸载后读回应成功");
        assert!(after.is_empty(), "卸载后不应再命中任何条目");
    }
}

#[test]
fn foreign_commands_are_not_counted_as_installed() {
    let home = TempDir::new().expect("临时 HOME");
    let agent = Agent::Codex;
    let definition = agent.definition();
    let file = hooks_file_of(agent, home.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    fs::write(
        &file,
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"other-tool hook stop"}]}]}}"#,
    )
    .expect("种入外来条目");

    let installed = installed_entries(definition, &file).expect("读回应成功");
    assert!(installed.is_empty(), "无本应用标记的条目不应命中");
}

#[test]
fn missing_and_blank_files_read_as_empty_without_writing() {
    for agent in [Agent::Codex, Agent::Antigravity] {
        let home = TempDir::new().expect("临时 HOME");
        let definition = agent.definition();
        let file = hooks_file_of(agent, home.path());

        let installed = installed_entries(definition, &file).expect("缺失文件应按空集合放行");
        assert!(installed.is_empty(), "缺失文件不应命中任何条目");
        assert!(!file.exists(), "读缺失文件不应创建落点");

        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, "  \n\t ").expect("种入空白文件");
        let before = file_bytes(&file).expect("空白文件应存在");
        let blank = installed_entries(definition, &file).expect("空白文件应按空集合放行");
        assert!(blank.is_empty(), "空白文件不应命中任何条目");
        assert_eq!(
            file_bytes(&file).as_deref(),
            Some(before.as_slice()),
            "读空白文件不应写盘"
        );
    }
}

#[test]
fn invalid_files_report_filename_prefixed_invalid_data_without_writing() {
    for agent in [Agent::Codex, Agent::Antigravity] {
        let home = TempDir::new().expect("临时 HOME");
        let definition = agent.definition();
        let file = hooks_file_of(agent, home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");

        let container = match definition.hook.install.shape {
            HooksShape::TopLevelKey(key) => key.to_owned(),
            HooksShape::HooksKey | HooksShape::ManagedScript { .. } => "hooks".to_owned(),
        };
        let cases: Vec<(&str, String, &str)> = vec![
            ("broken", "{broken".to_owned(), "line 1"),
            ("array", "[]".to_owned(), "顶层不是 JSON 对象"),
            (
                "container_not_object",
                format!(r#"{{"{container}":[]}}"#),
                "不是对象",
            ),
            (
                "event_not_array",
                format!(r#"{{"{container}":{{"Stop":{{}}}}}}"#),
                "不是数组",
            ),
        ];
        for (label, content, needle) in cases {
            fs::write(&file, &content).expect("种入非法文件");
            let before = file_bytes(&file).expect("文件应存在");
            let err = installed_entries(definition, &file).expect_err("非法文件应报错");
            expect_invalid(&err, &file, needle);
            assert_eq!(
                file_bytes(&file).as_deref(),
                Some(before.as_slice()),
                "{label} 案例读面不应写盘"
            );
        }
    }
}

#[test]
fn managed_script_read_preview_and_fail_closed_contract() {
    let dir = TempDir::new().expect("临时目录");
    let exe = dir.path().join("bin").join("forge");
    let file = dir.path().join("extensions").join("forge.ts");

    let mut definition = *Agent::ClaudeCode.definition();
    definition.hook.install.shape = HooksShape::ManagedScript {
        marker: "forge-studio:managed-hook",
        template: "/* forge-studio:managed-hook:begin\n{\"exe\":\"\",\"hooks\":{\"pre-tool-use\":false,\"worker-start\":false,\"worker-stop\":false,\"stop\":false}}\nforge-studio:managed-hook:end */\nconsole.log('ok');\n",
    };

    validate(&definition, &file).expect("缺失文件应放行");
    assert_eq!(
        installed_entries(&definition, &file).expect("缺失文件应为空"),
        Vec::new()
    );
    assert_eq!(
        install(&definition, &file, &exe).expect("安装应成功"),
        Outcome::Written
    );
    assert_eq!(
        installed_entries(&definition, &file).expect("安装后应全部命中"),
        HookEntry::ALL.to_vec()
    );

    let preview: Value = serde_json::from_str(&entry_preview(&definition, HookEntry::Stop, &exe))
        .expect("预览应为合法 JSON");
    assert_eq!(
        preview,
        serde_json::json!({
            "exe": exe.display().to_string(),
            "hooks": { "stop": true }
        })
    );

    assert_eq!(
        uninstall(&definition, &file).expect("卸载应成功"),
        Outcome::Removed
    );
    assert!(!file.exists(), "卸载后托管脚本文件应被删除");

    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
    fs::write(&file, "console.log('custom');\n").expect("写入无标记文件");
    let err = install(&definition, &file, &exe).expect_err("应拒绝覆写无标记文件");
    expect_invalid(&err, &file, "缺少托管标记");
}

#[test]
fn opencode_managed_script_independent_toggle_and_full_uninstall_removes_file() {
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let exe = home.path().join("bin").join("forge");
    let agent = Agent::OpenCode;
    let definition = agent.definition();

    for (scope, root) in [(Scope::User, home.path()), (Scope::Project, project.path())] {
        let file = definition.install.layout(scope).hooks_file.resolve(root);
        assert!(
            file.ends_with("plugins/forge.ts"),
            "OpenCode 钩子落点应为 plugins/forge.ts：{}",
            file.display()
        );
        validate(definition, &file).expect("缺失文件应放行");
        assert_eq!(
            installed_entries(definition, &file).expect("缺失文件应为空"),
            Vec::new()
        );

        let ordered = [
            (HookEntry::PreToolUse, "pre-tool-use"),
            (HookEntry::WorkerStart, "worker-start"),
            (HookEntry::WorkerStop, "worker-stop"),
            (HookEntry::Stop, "stop"),
        ];

        for (index, &(entry, cli_key)) in ordered.iter().enumerate() {
            let outcome = install_hook_entry(agent, scope, root, entry, &exe, &mut |_, _| {})
                .expect("单条安装应成功");
            assert_eq!(outcome, Outcome::Written);
            assert!(file.exists(), "安装任一条目后 plugins/forge.ts 应存在");

            let installed = installed_entries(definition, &file).expect("读回应成功");
            assert_eq!(installed.len(), index + 1);
            assert!(installed.contains(&entry));

            let preview: Value = serde_json::from_str(&entry_preview(definition, entry, &exe))
                .expect("预览应为合法 JSON");
            assert_eq!(
                preview,
                serde_json::json!({
                    "exe": exe.display().to_string(),
                    "hooks": { cli_key: true }
                })
            );
        }

        assert_eq!(
            installed_entries(definition, &file).expect("全装后读回应成功"),
            HookEntry::ALL.to_vec()
        );

        for (index, &(entry, _)) in ordered.iter().enumerate() {
            let outcome = uninstall_hook_entry(agent, scope, root, entry, &mut |_, _| {})
                .expect("单条卸载应成功");
            assert_eq!(outcome, Outcome::Removed);
            let is_last = index + 1 == ordered.len();
            if is_last {
                assert!(!file.exists(), "4 条全关后应物理删除 plugins/forge.ts");
                assert_eq!(
                    installed_entries(definition, &file).expect("删文件后读回应为空"),
                    Vec::new()
                );
                assert!(!file.exists(), "读缺失文件不得重建 plugins/forge.ts");
            } else {
                assert!(file.exists(), "仍有启用钩子时 plugins/forge.ts 应保留");
                let remaining = installed_entries(definition, &file).expect("读回应成功");
                assert_eq!(remaining.len(), ordered.len() - index - 1);
                assert!(!remaining.contains(&entry));
            }
        }
    }
}

#[test]
fn opencode_managed_script_fail_closed_on_malformed_or_unmarked_file() {
    let project = TempDir::new().expect("临时项目");
    let exe = project.path().join("bin").join("forge");
    let agent = Agent::OpenCode;
    let definition = agent.definition();
    let file = definition
        .install
        .layout(Scope::Project)
        .hooks_file
        .resolve(project.path());
    fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");

    let cases = [
        (
            "unmarked",
            "export default function userPlugin() {}\n",
            "缺少托管标记",
        ),
        ("blank", "   \n\t ", "缺少托管标记"),
        (
            "missing_end",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{\"pre-tool-use\":true,\"worker-start\":false,\"worker-stop\":false,\"stop\":false}}\n",
            "托管标记不成对",
        ),
        (
            "broken_json",
            "/* forge-studio:managed-hook:begin\n{broken\nforge-studio:managed-hook:end */\n",
            "line 1",
        ),
        (
            "missing_hook_key",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{\"pre-tool-use\":true,\"worker-start\":true,\"worker-stop\":true}}\nforge-studio:managed-hook:end */\n",
            "stop",
        ),
    ];

    for (label, content, needle) in cases {
        fs::write(&file, content).expect("写入异常文件");
        let before = file_bytes(&file).expect("文件应存在");

        let validate_err = validate(definition, &file).expect_err("validate 应 fail-closed");
        expect_invalid(&validate_err, &file, needle);

        let read_err =
            installed_entries(definition, &file).expect_err("installed_entries 应 fail-closed");
        expect_invalid(&read_err, &file, needle);

        let install_err = install(definition, &file, &exe).expect_err("install 应拒绝覆写");
        expect_invalid(&install_err, &file, needle);

        let uninstall_err = uninstall(definition, &file).expect_err("uninstall 应拒绝删除");
        expect_invalid(&uninstall_err, &file, needle);

        let entry_install_err = install_hook_entry(
            agent,
            Scope::Project,
            project.path(),
            HookEntry::PreToolUse,
            &exe,
            &mut |_, _| {},
        )
        .expect_err("install_hook_entry 应 fail-closed");
        assert!(
            entry_install_err.to_string().contains("forge.ts "),
            "{label} 单条安装错误应带文件名前缀：{entry_install_err}"
        );

        let entry_uninstall_err = uninstall_hook_entry(
            agent,
            Scope::Project,
            project.path(),
            HookEntry::PreToolUse,
            &mut |_, _| {},
        )
        .expect_err("uninstall_hook_entry 应 fail-closed");
        assert!(
            entry_uninstall_err.to_string().contains("forge.ts "),
            "{label} 单条卸载错误应带文件名前缀：{entry_uninstall_err}"
        );

        assert_eq!(
            file_bytes(&file).as_deref(),
            Some(before.as_slice()),
            "{label} 失败后文件内容必须保持零改动"
        );
    }
}
