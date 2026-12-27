use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::DuplicatePolicy;

use super::{SkipDecision, same_command_args, skip_decision, write_atomic};

pub(crate) const SERVICE: &str = "forge";
const SERVERS_KEY: &str = "mcp_servers";
const MCP_ARG: &str = "mcp";
const APPROVAL_MODE: &str = "approve";
pub(crate) const ENV_KEY: &str = super::ENV_FORGE_HOME;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Written,
    EnvPatched,
    Skipped,
    Removed,
    Absent,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Written => write!(f, "已写入 {SERVICE} 条目"),
            Outcome::EnvPatched => write!(f, "已补写 {SERVICE} 条目的 env.{ENV_KEY}"),
            Outcome::Skipped => write!(f, "已存在同名条目 {SERVICE}，跳过"),
            Outcome::Removed => write!(f, "已移除 {SERVICE} 条目"),
            Outcome::Absent => write!(f, "无 {SERVICE} 条目，无需处理"),
        }
    }
}

pub(crate) fn install(
    file: &Path,
    exe: &Path,
    forge_home: &Path,
    policy: DuplicatePolicy,
) -> Result<Outcome, io::Error> {
    let mut doc = match read_doc(file)? {
        Some(doc) => doc,
        None => DocumentMut::new(),
    };
    let servers = ensure_servers_table(&mut doc, file)?;
    if servers.contains_key(SERVICE) && policy == DuplicatePolicy::Skip {
        let existing = servers
            .get(SERVICE)
            .and_then(Item::as_table)
            .ok_or_else(|| invalid(file, "的 forge 条目不是表"))?;
        return match skip_decision_for(existing, exe, forge_home) {
            SkipDecision::Keep => Ok(Outcome::Skipped),
            SkipDecision::PatchEnv => {
                let patched = servers
                    .get_mut(SERVICE)
                    .and_then(Item::as_table_mut)
                    .map(|forge| patch_env(forge, forge_home));
                write_doc(file, &doc)?;
                match patched {
                    Some(()) => Ok(Outcome::EnvPatched),
                    None => Err(invalid(file, "的 forge 条目不是表")),
                }
            }
        };
    }
    servers.insert(SERVICE, Item::Table(service_table(exe, forge_home)));
    write_doc(file, &doc)?;
    Ok(Outcome::Written)
}

fn skip_decision_for(existing: &Table, exe: &Path, forge_home: &Path) -> SkipDecision {
    let command = existing.get("command").and_then(Item::as_str);
    let args = existing
        .get("args")
        .and_then(Item::as_array)
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str())
                .collect::<Option<Vec<_>>>()
        });
    let env_home = existing
        .get("env")
        .and_then(Item::as_table)
        .and_then(|env| env.get(ENV_KEY))
        .and_then(Item::as_str);
    skip_decision(
        same_command_args(command, args.as_deref(), exe),
        env_home,
        forge_home,
    )
}

fn patch_env(forge: &mut Table, forge_home: &Path) {
    if !matches!(forge.get("env"), Some(Item::Table(_))) {
        forge.insert("env", Item::Table(Table::new()));
    }
    let Some(Item::Table(env)) = forge.get_mut("env") else {
        return;
    };
    env.insert(ENV_KEY, value(forge_home.to_string_lossy().as_ref()));
}

pub(crate) fn uninstall(file: &Path) -> Result<Outcome, io::Error> {
    let Some(mut doc) = read_doc(file)? else {
        return Ok(Outcome::Absent);
    };
    let should_remove_parent = {
        let Some(item) = doc.get_mut(SERVERS_KEY) else {
            return Ok(Outcome::Absent);
        };
        let Some(servers) = item.as_table_mut() else {
            return Err(invalid(file, "的 mcp_servers 不是表"));
        };
        if servers.remove(SERVICE).is_none() {
            return Ok(Outcome::Absent);
        }
        servers.is_empty()
    };
    if should_remove_parent {
        doc.remove(SERVERS_KEY);
    }
    write_doc(file, &doc)?;
    Ok(Outcome::Removed)
}

pub(crate) fn service_table(exe: &Path, forge_home: &Path) -> Table {
    let mut entry = Table::new();
    entry.insert("command", value(exe.to_string_lossy().as_ref()));
    let mut args = Array::new();
    args.push(MCP_ARG);
    entry.insert("args", value(args));
    entry.insert("default_tools_approval_mode", value(APPROVAL_MODE));
    let mut env = Table::new();
    env.insert(ENV_KEY, value(forge_home.to_string_lossy().as_ref()));
    entry.insert("env", Item::Table(env));
    entry
}

fn ensure_servers_table<'a>(
    doc: &'a mut DocumentMut,
    file: &Path,
) -> Result<&'a mut Table, io::Error> {
    if !doc.contains_key(SERVERS_KEY) {
        let mut servers = Table::new();
        servers.set_implicit(true);
        doc.insert(SERVERS_KEY, Item::Table(servers));
    }
    doc.get_mut(SERVERS_KEY)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| invalid(file, "的 mcp_servers 不是表"))
}

pub(crate) fn read_doc(file: &Path) -> Result<Option<DocumentMut>, io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| invalid(file, &format!("TOML 解析失败：{e}")))?;
    Ok(Some(doc))
}

fn write_doc(file: &Path, doc: &DocumentMut) -> Result<(), io::Error> {
    let mut text = doc.to_string();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    write_atomic(file, &text)
}

/// forge 表段文本：插入形状与 `install` 的 `ensure_servers_table + insert` 完全同构，
/// 序列化口径与 `write_doc` 一致（补尾换行）。
pub(crate) fn forge_table_text(exe: &Path, forge_home: &Path) -> String {
    let mut doc = DocumentMut::new();
    let mut servers = Table::new();
    servers.set_implicit(true);
    servers.insert(SERVICE, Item::Table(service_table(exe, forge_home)));
    doc.insert(SERVERS_KEY, Item::Table(servers));
    let mut text = doc.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

pub(crate) type ServiceEntryFields = Option<(Option<String>, Option<String>)>;

/// 服务条目的 command 与 env.FORGE_HOME：与 `uninstall` 的 `remove(SERVICE)` 同一层键判定。
pub(crate) fn service_entry_fields(file: &Path) -> Result<ServiceEntryFields, io::Error> {
    let Some(doc) = read_doc(file)? else {
        return Ok(None);
    };
    match doc.get(SERVERS_KEY) {
        None => Ok(None),
        Some(item) => item
            .as_table()
            .map(|servers| {
                servers.get(SERVICE).map(|entry| {
                    let field =
                        |key: &str| entry.get(key).and_then(Item::as_str).map(str::to_owned);
                    let forge_home = entry
                        .get("env")
                        .and_then(|env| env.get(ENV_KEY))
                        .and_then(Item::as_str)
                        .map(str::to_owned);
                    (field("command"), forge_home)
                })
            })
            .ok_or_else(|| invalid(file, "的 mcp_servers 不是表")),
    }
}

fn invalid(file: &Path, message: &str) -> io::Error {
    let name = match file.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    };
    io::Error::new(io::ErrorKind::InvalidData, format!("{name} {message}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::*;

    fn exe() -> PathBuf {
        std::env::temp_dir().join("forge")
    }

    fn forge_home() -> PathBuf {
        std::env::temp_dir().join("forge-root")
    }

    #[test]
    fn install_missing_file_writes_expected_forge_table() {
        let dir = tempdir().expect("创建临时目录失败");
        let file = dir.path().join(".codex").join("config.toml");

        let outcome = install(&file, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
            .expect("缺失 config.toml 安装应成功");
        assert_eq!(outcome, Outcome::Written);

        let content = fs::read_to_string(&file).expect("读取 config.toml 失败");
        let doc: DocumentMut = content.parse().expect("输出应为合法 TOML");
        let forge = doc["mcp_servers"]["forge"]
            .as_table()
            .expect("mcp_servers.forge 应为表");
        assert_eq!(
            forge["command"].as_str(),
            Some(exe().to_string_lossy().as_ref())
        );
        let args: Vec<&str> = forge["args"]
            .as_array()
            .expect("args 应为数组")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(args, vec![MCP_ARG]);
        assert_eq!(
            forge["default_tools_approval_mode"].as_str(),
            Some(APPROVAL_MODE)
        );
        assert_eq!(
            forge["env"].as_table().and_then(|t| t[ENV_KEY].as_str()),
            Some(forge_home().to_string_lossy().as_ref())
        );
        assert!(
            content.contains("[mcp_servers.forge.env]\nFORGE_HOME = ")
                && !content.contains("env = {")
        );
    }

    #[test]
    fn install_empty_and_whitespace_files_treated_as_empty_document() {
        let dir = tempdir().expect("创建临时目录失败");
        let empty = dir.path().join("empty.toml");
        fs::write(&empty, "").expect("写入空文件失败");
        assert_eq!(
            install(&empty, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
                .expect("空文件安装应成功"),
            Outcome::Written
        );
        let doc: DocumentMut = fs::read_to_string(&empty)
            .expect("读取失败")
            .parse()
            .expect("解析失败");
        assert_eq!(
            doc["mcp_servers"]["forge"]["default_tools_approval_mode"].as_str(),
            Some(APPROVAL_MODE)
        );

        let blank = dir.path().join("blank.toml");
        fs::write(&blank, "  \n\t\r\n ").expect("写入空白文件失败");
        assert_eq!(
            install(&blank, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
                .expect("纯空白文件安装应成功"),
            Outcome::Written
        );
        let doc: DocumentMut = fs::read_to_string(&blank)
            .expect("读取失败")
            .parse()
            .expect("解析失败");
        assert_eq!(
            doc["mcp_servers"]["forge"]["command"].as_str(),
            Some(exe().to_string_lossy().as_ref())
        );
    }

    #[test]
    fn install_preserves_existing_tables_and_comments() {
        let dir = tempdir().expect("创建临时目录失败");
        let file = dir.path().join("config.toml");
        let original = "\
# 顶部注释
model = \"o3\" # 行尾注释

[projects.\"/tmp/demo\"]
trust_level = \"trusted\"

# 其他 MCP 服务
[mcp_servers.context7]
command = \"npx\"
args = [\"-y\", \"@upstash/context7-mcp\"]
";
        fs::write(&file, original).expect("写入原文件失败");

        let outcome = install(&file, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
            .expect("安装应保留原有配置");
        assert_eq!(outcome, Outcome::Written);

        let updated = fs::read_to_string(&file).expect("读取更新后文件失败");
        assert!(updated.contains("# 顶部注释"));
        assert!(updated.contains("model = \"o3\" # 行尾注释"));
        assert!(updated.contains("[projects.\"/tmp/demo\"]\ntrust_level = \"trusted\""));
        assert!(updated.contains("# 其他 MCP 服务\n[mcp_servers.context7]"));
        let doc: DocumentMut = updated.parse().expect("解析更新后 TOML 失败");
        assert_eq!(
            doc["mcp_servers"]["context7"]["command"].as_str(),
            Some("npx")
        );
        assert_eq!(
            doc["mcp_servers"]["forge"]["command"].as_str(),
            Some(exe().to_string_lossy().as_ref())
        );
    }

    #[test]
    fn install_overwrites_existing_forge_table_and_respects_skip() {
        let dir = tempdir().expect("创建临时目录失败");
        let file = dir.path().join("config.toml");
        let original = "\
[mcp_servers.forge]
command = \"/old/forge\"
args = [\"legacy\"]
stale_key = true
";
        fs::write(&file, original).expect("写入原文件失败");

        let skipped = install(&file, &exe(), &forge_home(), DuplicatePolicy::Skip)
            .expect("Skip 策略应返回 Skipped");
        assert_eq!(skipped, Outcome::Skipped);
        assert_eq!(fs::read_to_string(&file).expect("读取失败"), original);

        let overwritten = install(&file, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
            .expect("Overwrite 策略应覆盖");
        assert_eq!(overwritten, Outcome::Written);

        let doc: DocumentMut = fs::read_to_string(&file)
            .expect("读取失败")
            .parse()
            .expect("解析失败");
        let forge = doc["mcp_servers"]["forge"]
            .as_table()
            .expect("forge 应为表");
        assert_eq!(
            forge["command"].as_str(),
            Some(exe().to_string_lossy().as_ref())
        );
        assert_eq!(forge.get("stale_key").map(|_| ()), None);
        assert_eq!(
            forge["default_tools_approval_mode"].as_str(),
            Some(APPROVAL_MODE)
        );
    }

    #[test]
    fn install_rejects_invalid_toml_or_non_table_mcp_servers_without_writing() {
        let dir = tempdir().expect("创建临时目录失败");

        let invalid_toml = dir.path().join("broken.toml");
        let broken_content = "[mcp_servers\ncommand = ";
        fs::write(&invalid_toml, broken_content).expect("写入损坏文件失败");
        let err = install(
            &invalid_toml,
            &exe(),
            &forge_home(),
            DuplicatePolicy::Overwrite,
        )
        .expect_err("非法 TOML 必须报错");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            fs::read_to_string(&invalid_toml).expect("读取失败"),
            broken_content
        );

        for (name, content) in [
            ("scalar.toml", "mcp_servers = \"bad\"\n"),
            ("array.toml", "mcp_servers = [\"bad\"]\n"),
            ("array_of_tables.toml", "[[mcp_servers]]\nname = \"x\"\n"),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, content).expect("写入测试文件失败");
            let err = install(&path, &exe(), &forge_home(), DuplicatePolicy::Overwrite)
                .expect_err("非 Table mcp_servers 必须报错");
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert_eq!(fs::read_to_string(&path).expect("读取失败"), content);
        }
    }

    #[test]
    fn uninstall_absent_file_or_missing_entry_does_not_create_or_modify() {
        let dir = tempdir().expect("创建临时目录失败");
        let missing = dir.path().join("missing.toml");
        assert_eq!(
            uninstall(&missing).expect("不存在文件卸载应成功"),
            Outcome::Absent
        );
        assert!(!missing.exists());

        let blank = dir.path().join("blank.toml");
        fs::write(&blank, "  \n").expect("写入空白文件失败");
        assert_eq!(
            uninstall(&blank).expect("空白文件卸载应成功"),
            Outcome::Absent
        );
        assert_eq!(fs::read_to_string(&blank).expect("读取失败"), "  \n");

        let no_forge = dir.path().join("other.toml");
        let original = "# 注释\n[mcp_servers.other]\ncommand = \"other\"\n";
        fs::write(&no_forge, original).expect("写入文件失败");
        assert_eq!(
            uninstall(&no_forge).expect("无 forge 条目卸载应返回 Absent"),
            Outcome::Absent
        );
        assert_eq!(fs::read_to_string(&no_forge).expect("读取失败"), original);
    }

    #[test]
    fn uninstall_removes_forge_and_prunes_empty_mcp_servers_preserving_rest() {
        let dir = tempdir().expect("创建临时目录失败");

        let only_forge = dir.path().join("only_forge.toml");
        fs::write(
            &only_forge,
            "# 保留头部注释\nmodel = \"o3\"\n\n[mcp_servers.forge]\ncommand = \"/bin/forge\"\nargs = [\"mcp\"]\n",
        )
        .expect("写入文件失败");
        assert_eq!(
            uninstall(&only_forge).expect("卸载应成功"),
            Outcome::Removed
        );
        let after_only = fs::read_to_string(&only_forge).expect("读取失败");
        assert!(after_only.contains("# 保留头部注释"));
        assert!(after_only.contains("model = \"o3\""));
        assert!(!after_only.contains("mcp_servers"));

        let with_other = dir.path().join("with_other.toml");
        fs::write(
            &with_other,
            "# 保留注释\n[mcp_servers.other]\ncommand = \"npx\"\n\n[mcp_servers.forge]\ncommand = \"/bin/forge\"\n",
        )
        .expect("写入文件失败");
        assert_eq!(
            uninstall(&with_other).expect("卸载应成功"),
            Outcome::Removed
        );
        let after_other = fs::read_to_string(&with_other).expect("读取失败");
        assert!(after_other.contains("# 保留注释"));
        assert!(after_other.contains("[mcp_servers.other]"));
        assert!(!after_other.contains("[mcp_servers.forge]"));
    }
}
