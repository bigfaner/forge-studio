//! settings.json 的 MCP 放行规则：只增删 `mcp(forge/*)` 这一条，
//! 其余内容保持 JSON 语义等价（不比键序与空白）。

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::write_atomic;

pub(crate) const RULE: &str = "mcp(forge/*)";
const PERMISSIONS_KEY: &str = "permissions";
const ALLOW_KEY: &str = "allow";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Added,
    AlreadyAllowed,
    Removed,
    NotAllowed,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Added => write!(f, "已添加放行规则 {RULE}"),
            Outcome::AlreadyAllowed => write!(f, "放行规则 {RULE} 已存在，跳过"),
            Outcome::Removed => write!(f, "已移除放行规则 {RULE}"),
            Outcome::NotAllowed => write!(f, "无放行规则 {RULE}，无需处理"),
        }
    }
}

pub(crate) fn install(file: &Path) -> Result<Outcome, io::Error> {
    let (mut root, allow) = read_allow(file)?;
    if allow.iter().any(|v| v == RULE) {
        return Ok(Outcome::AlreadyAllowed);
    }
    let mut allow = allow;
    allow.push(Value::String(RULE.to_owned()));
    set_allow(&mut root, allow)?;
    write_root(file, &root)?;
    Ok(Outcome::Added)
}

pub(crate) fn uninstall(file: &Path) -> Result<Outcome, io::Error> {
    let (mut root, allow) = read_allow(file)?;
    let remaining: Vec<Value> = allow
        .iter()
        .filter(|v| v.as_str() != Some(RULE))
        .cloned()
        .collect();
    if remaining.len() == allow.len() {
        return Ok(Outcome::NotAllowed);
    }
    set_allow(&mut root, remaining)?;
    write_root(file, &root)?;
    Ok(Outcome::Removed)
}

fn invalid(file: &Path, message: &str) -> io::Error {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    io::Error::new(io::ErrorKind::InvalidData, format!("{name} {message}"))
}

fn read_allow(file: &Path) -> Result<(Value, Vec<Value>), io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok((Value::Object(serde_json::Map::new()), Vec::new()));
    }
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let object = root
        .as_object()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))?;
    let allow = match object.get(PERMISSIONS_KEY) {
        None | Some(Value::Null) => Vec::new(),
        Some(permissions) => match permissions.get(ALLOW_KEY) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.clone(),
            Some(_) => return Err(invalid(file, "的 permissions.allow 不是数组")),
        },
    };
    Ok((root, allow))
}

fn set_allow(root: &mut Value, allow: Vec<Value>) -> Result<(), io::Error> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "顶层不是 JSON 对象"))?;
    let permissions = object
        .entry(PERMISSIONS_KEY.to_owned())
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !permissions.is_object() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "permissions 不是 JSON 对象",
        ));
    }
    if let Some(permissions) = permissions.as_object_mut() {
        permissions.insert(ALLOW_KEY.to_owned(), Value::Array(allow));
    }
    Ok(())
}

fn write_root(file: &Path, root: &Value) -> Result<(), io::Error> {
    let mut text = serde_json::to_string_pretty(root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    text.push('\n');
    write_atomic(file, &text)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::{Value, json};
    use tempfile::tempdir;

    use super::*;

    fn settings_path(home: &Path) -> PathBuf {
        home.join(".gemini")
            .join("antigravity-cli")
            .join("settings.json")
    }

    fn read_json(file: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(file).expect("读取 settings.json"))
            .expect("应为合法 JSON")
    }

    fn contains_rule(file: &Path) -> bool {
        read_json(file)["permissions"]["allow"]
            .as_array()
            .expect("allow 应为数组")
            .iter()
            .any(|v| v == RULE)
    }

    #[test]
    fn install_creates_missing_settings_file_with_rule() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        assert_eq!(install(&file).expect("安装应成功"), Outcome::Added);
        assert!(contains_rule(&file));
    }

    #[test]
    fn install_keeps_other_keys_and_rule_entries_semantically() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(
            &file,
            r#"{
  "permissions": { "allow": ["shell(npm /*)"], "deny": ["shell(rm /*)"] },
  "theme": "dark",
  "nested": { "key": [1, 2, 3] }
}
"#,
        )
        .expect("种入既有配置");
        let before: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读取")).unwrap();
        assert_eq!(install(&file).expect("安装应成功"), Outcome::Added);
        let after = read_json(&file);
        let mut expected = before.clone();
        expected["permissions"]["allow"] = json!(["shell(npm /*)", RULE]);
        assert_eq!(after, expected, "除新增规则外 JSON 语义不变");
    }

    #[test]
    fn repeated_install_does_not_duplicate_rule() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, r#"{"permissions":{"allow":["mcp(forge/*)"]}}"#).expect("种入既有配置");
        let before = fs::read_to_string(&file).expect("读取");
        assert_eq!(install(&file).expect("安装应成功"), Outcome::AlreadyAllowed);
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            before,
            "已有规则时零写入"
        );
        let root = read_json(&file);
        let allow = root["permissions"]["allow"].as_array().expect("allow");
        assert_eq!(
            allow.iter().filter(|v| v.as_str() == Some(RULE)).count(),
            1,
            "不产生重复条目"
        );
    }

    #[test]
    fn invalid_json_errors_without_touching_file() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        let before = "{ not json";
        fs::write(&file, before).expect("种入非法 JSON");
        match install(&file) {
            Ok(_) => panic!("非法 JSON 应报错"),
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{e}"),
        }
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            before,
            "报错时零写入"
        );
    }

    #[test]
    fn non_object_root_errors_without_touching_file() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, "[1, 2]\n").expect("种入非对象 JSON");
        match install(&file) {
            Ok(_) => panic!("顶层非对象应报错"),
            Err(e) => assert!(
                e.to_string().contains("顶层不是 JSON 对象"),
                "错误应指明原因：{e}"
            ),
        }
        assert_eq!(fs::read_to_string(&file).expect("读取"), "[1, 2]\n");
    }

    #[test]
    fn non_array_allow_errors_without_touching_file() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, r#"{"permissions":{"allow":"mcp(forge/*)"}}"#).expect("种入非数组 allow");
        match install(&file) {
            Ok(_) => panic!("allow 非数组应报错"),
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{e}"),
        }
        // ast-grep-ignore: no-json-key-order-assertions —— 零写入检查，字面量为测试预置输入而非产品序列化
        assert_eq!(
            fs::read_to_string(&file).expect("读取"),
            r#"{"permissions":{"allow":"mcp(forge/*)"}}"#
        );
    }

    #[test]
    fn uninstall_removes_rule_and_keeps_other_entries() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(
            &file,
            r#"{"permissions":{"allow":["shell(npm /*)", "mcp(forge/*)"]},"theme":"dark"}"#,
        )
        .expect("种入既有配置");
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::Removed);
        let after = read_json(&file);
        assert_eq!(after["permissions"]["allow"], json!(["shell(npm /*)"]));
        assert_eq!(after["theme"], "dark");
    }

    #[test]
    fn uninstall_keeps_empty_allow_array_when_it_was_the_only_rule() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, r#"{"permissions":{"allow":["mcp(forge/*)"]}}"#).expect("种入既有配置");
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::Removed);
        assert_eq!(read_json(&file)["permissions"]["allow"], json!([]));
    }

    #[test]
    fn uninstall_without_rule_is_noop() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        fs::create_dir_all(file.parent().expect("父目录")).expect("建目录");
        fs::write(&file, r#"{"permissions":{"allow":["shell(npm /*)"]}}"#).expect("种入既有配置");
        let before = fs::read_to_string(&file).expect("读取");
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::NotAllowed);
        assert_eq!(fs::read_to_string(&file).expect("读取"), before);
    }

    #[test]
    fn missing_file_uninstall_is_noop_without_writing() {
        let home = tempdir().expect("临时 HOME");
        let file = settings_path(home.path());
        assert_eq!(uninstall(&file).expect("卸载应成功"), Outcome::NotAllowed);
        assert!(!file.exists(), "无文件时不应落盘");
    }

    mod wiring {
        use super::*;
        use tempfile::tempdir;

        use super::super::super::InstallRequest;
        use super::super::super::run;
        use crate::Agent;
        use crate::layout::Scope;
        use forge_infra::ports::{CommandRunner, RunError, RunOutput};
        use serde_json::json;
        use std::path::Path;

        struct RefuseRunner;

        impl CommandRunner for RefuseRunner {
            fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
                Err(RunError {
                    message: "Antigravity 安装不得调用命令执行器".to_owned(),
                    timed_out: false,
                })
            }
        }

        fn agy_request<'a>(
            scope: Scope,
            uninstall: bool,
            home: &'a Path,
            project: &'a Path,
            exe: &'a Path,
        ) -> InstallRequest<'a> {
            InstallRequest {
                scope,
                uninstall,
                forge_home: home,
                home_root: home,
                project_root: project,
                exe,
                runner: &RefuseRunner,
                claude_command: None,
                now_utc: chrono::Utc::now(),
                eager_tool_names: &[],
                duplicate_override: None,
                custom_skills: &[],
                custom_experts: &[],
            }
        }

        #[test]
        fn agy_user_install_adds_rule_and_uninstall_removes_it() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            run(
                Agent::Antigravity,
                &agy_request(Scope::User, false, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("安装应成功");
            let file = settings_path(home.path());
            assert!(contains_rule(&file));
            assert!(file.exists());
            run(
                Agent::Antigravity,
                &agy_request(Scope::User, true, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("卸载应成功");
            assert_eq!(read_json(&file)["permissions"]["allow"], json!([]));
        }

        #[test]
        fn agy_project_install_does_not_write_settings() {
            let home = tempdir().expect("临时 HOME");
            let project = tempdir().expect("临时项目");
            let exe = std::env::current_exe().expect("测试进程应有可执行路径");
            run(
                Agent::Antigravity,
                &agy_request(Scope::Project, false, home.path(), project.path(), &exe),
                &mut |_, _| {},
            )
            .expect("安装应成功");
            assert!(
                !settings_path(home.path()).exists(),
                "项目级安装不写 HOME 根下 settings.json"
            );
        }
    }
}
