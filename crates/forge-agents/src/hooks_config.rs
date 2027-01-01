//! hooks 配置读写的解释器：按 `HooksShape` 分派写入与摘除，条目表、
//! 顶层键形状与卸载空键行为全部读定义；条目带本应用标记，重复安装幂等，
//! 卸载按标记只摘自己的，其余内容不动。

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::definition::{AgentDefinition, HookEntry, HookEvent, HooksShape, WindowsHookShell};

const HOOKS_KEY: &str = "hooks";
const TIMEOUT: u64 = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Written,
    Removed,
    Absent,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Written => write!(f, "hook 配置已写入"),
            Outcome::Removed => write!(f, "hook 配置已移除"),
            Outcome::Absent => write!(f, "无本应用 hook 条目，无需处理"),
        }
    }
}

pub(crate) struct Entry {
    pub(crate) event: &'static str,
    pub(crate) matcher: Option<&'static str>,
    pub(crate) cli: &'static str,
}

pub(crate) fn event_name(event: HookEvent) -> &'static str {
    match event {
        HookEvent::PreToolUse => "PreToolUse",
        HookEvent::SubagentStart => "SubagentStart",
        HookEvent::SubagentStop => "SubagentStop",
        HookEvent::SessionStart => "SessionStart",
        HookEvent::Stop => "Stop",
    }
}

pub(crate) fn entry_cli(entry: HookEntry) -> &'static str {
    match entry {
        HookEntry::PreToolUse => "pre-tool-use",
        HookEntry::WorkerStart => "worker-start",
        HookEntry::WorkerStop => "worker-stop",
        HookEntry::Stop => "stop",
    }
}

fn entries(definition: &AgentDefinition) -> Vec<Entry> {
    definition
        .hook
        .install
        .entries
        .iter()
        .map(|(event, matcher, entry)| Entry {
            event: event_name(*event),
            matcher: *matcher,
            cli: entry_cli(*entry),
        })
        .collect()
}

pub(crate) fn command(exe: &Path, entry: &Entry, definition: &AgentDefinition) -> String {
    let tail = format!(
        "hook {} --agent {}",
        entry.cli, definition.identity.cli_name
    );
    if cfg!(windows) && definition.hook.install.windows_shell == WindowsHookShell::PowerShell {
        return format!("& \"{}\" {tail}", exe.display());
    }
    format!("\"{}\" {tail}", exe.display())
}

fn handler(command_text: &str) -> Value {
    serde_json::json!({
        "type": "command",
        "command": command_text,
        "timeout": TIMEOUT,
    })
}

fn group_with(matcher: Option<&'static str>, handler: Value) -> Value {
    let mut group = Map::new();
    if let Some(matcher) = matcher {
        group.insert("matcher".to_owned(), Value::String(matcher.to_owned()));
    }
    group.insert("hooks".to_owned(), Value::Array(vec![handler]));
    Value::Object(group)
}

fn marker(entry: &Entry, definition: &AgentDefinition) -> String {
    format!(
        "hook {} --agent {}",
        entry.cli, definition.identity.cli_name
    )
}

fn handler_matches(node: &Value, needle: &str) -> bool {
    node.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(needle))
}

fn is_our_entry(node: &Value, entry: &Entry, definition: &AgentDefinition) -> bool {
    let needle = marker(entry, definition);
    handler_matches(node, &needle)
        || node
            .get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|handlers| handlers.iter().any(|h| handler_matches(h, &needle)))
}

fn read_object(file: &Path) -> Result<Map<String, Value>, io::Error> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    let root: Value = serde_json::from_str(&text).map_err(|e| invalid(file, &e.to_string()))?;
    root.as_object()
        .cloned()
        .ok_or_else(|| invalid(file, "顶层不是 JSON 对象"))
}

fn invalid(file: &Path, message: &str) -> io::Error {
    let name = file
        .file_name()
        .map_or_else(String::new, |n| format!("{} ", n.to_string_lossy()));
    io::Error::new(io::ErrorKind::InvalidData, format!("{name}{message}"))
}

fn write_root(file: &Path, root: Map<String, Value>) -> Result<(), io::Error> {
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    text.push('\n');
    write_atomic(file, &text)
}

fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径缺少文件名"))?;
    let tmp_name = format!(
        ".{}.tmp-{}",
        file_name.to_string_lossy(),
        std::process::id()
    );
    let tmp = path.with_file_name(tmp_name);
    fs::write(&tmp, content)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn validate(definition: &AgentDefinition, file: &Path) -> Result<(), io::Error> {
    if let HooksShape::ManagedScript { marker, .. } = definition.hook.install.shape {
        let _ = read_managed_header(definition, file, marker)?;
        return Ok(());
    }
    let root = read_object(file)?;
    if matches!(definition.hook.install.shape, HooksShape::HooksKey)
        && let Some(hooks_val) = root.get(HOOKS_KEY)
    {
        let hooks = hooks_val
            .as_object()
            .ok_or_else(|| invalid(file, "的 hooks 不是对象"))?;
        for entry in entries(definition) {
            if let Some(event_val) = hooks.get(entry.event)
                && !event_val.is_array()
            {
                return Err(invalid(file, &format!("的 hooks.{} 不是数组", entry.event)));
            }
        }
    }
    Ok(())
}

pub fn installed_entries(
    definition: &AgentDefinition,
    file: &Path,
) -> Result<Vec<HookEntry>, io::Error> {
    if let HooksShape::ManagedScript { marker, .. } = definition.hook.install.shape {
        let Some(header) = read_managed_header(definition, file, marker)? else {
            return Ok(Vec::new());
        };
        return Ok(definition
            .hook
            .install
            .entries
            .iter()
            .filter(|(_, _, entry)| header.hooks.get(entry_cli(*entry)) == Some(&true))
            .map(|(_, _, entry)| *entry)
            .collect());
    }
    let root = read_object(file)?;
    let mut installed = Vec::new();
    for (event, matcher, entry) in definition.hook.install.entries {
        let item = Entry {
            event: event_name(*event),
            matcher: *matcher,
            cli: entry_cli(*entry),
        };
        let Some(event_val) = event_value(&root, definition, file, item.event)? else {
            continue;
        };
        let nodes = event_val
            .as_array()
            .ok_or_else(|| invalid(file, &format!("的 {} 不是数组", item.event)))?;
        if nodes
            .iter()
            .any(|node| is_our_entry(node, &item, definition))
        {
            installed.push(*entry);
        }
    }
    Ok(installed)
}

pub(crate) fn external_entries(
    definition: &AgentDefinition,
    file: &Path,
) -> Result<Vec<crate::views::ExternalHook>, io::Error> {
    let container_keys: &[&str] = match definition.hook.install.shape {
        HooksShape::HooksKey => &[HOOKS_KEY],
        HooksShape::TopLevelKey(name) => &[name, HOOKS_KEY],
        HooksShape::ManagedScript { .. } => return Ok(Vec::new()),
    };
    let root = read_object(file)?;
    let mut external = Vec::new();
    for &key in container_keys {
        let Some(node) = root.get(key) else {
            continue;
        };
        let events = node
            .as_object()
            .ok_or_else(|| invalid(file, &format!("的 {key} 不是对象")))?;
        for (event, event_val) in events {
            let nodes = event_val
                .as_array()
                .ok_or_else(|| invalid(file, &format!("的 {event} 不是数组")))?;
            collect_external_event_hooks(definition, event, nodes, &mut external);
        }
    }
    Ok(external)
}

fn collect_external_event_hooks(
    definition: &AgentDefinition,
    event: &str,
    nodes: &[Value],
    out: &mut Vec<crate::views::ExternalHook>,
) {
    let our_needles: Vec<String> = entries(definition)
        .into_iter()
        .filter(|item| item.event == event)
        .map(|item| marker(&item, definition))
        .collect();
    let is_ours = |handler: &Value| {
        our_needles
            .iter()
            .any(|needle| handler_matches(handler, needle))
    };

    for node in nodes {
        let matcher = node
            .get("matcher")
            .and_then(Value::as_str)
            .map(str::to_owned);
        if let Some(handlers) = node.get("hooks").and_then(Value::as_array) {
            for handler in handlers {
                if !is_ours(handler) {
                    out.push(external_hook_from_handler(event, matcher.clone(), handler));
                }
            }
        } else if !is_ours(node) {
            out.push(external_hook_from_handler(event, matcher, node));
        }
    }
}

fn external_hook_from_handler(
    event: &str,
    matcher: Option<String>,
    handler: &Value,
) -> crate::views::ExternalHook {
    let command = handler.get("command").and_then(Value::as_str).map_or_else(
        || serde_json::to_string(handler).unwrap_or_default(),
        str::to_owned,
    );
    crate::views::ExternalHook {
        event_name: event.to_owned(),
        matcher,
        command,
    }
}

#[must_use]
pub fn entry_preview(definition: &AgentDefinition, entry: HookEntry, exe: &Path) -> String {
    let Some(&(event, matcher, _)) = definition
        .hook
        .install
        .entries
        .iter()
        .find(|(_, _, listed)| *listed == entry)
    else {
        return String::new();
    };
    let item = Entry {
        event: event_name(event),
        matcher,
        cli: entry_cli(entry),
    };
    if matches!(
        definition.hook.install.shape,
        HooksShape::ManagedScript { .. }
    ) {
        let preview = serde_json::json!({
            "exe": exe.display().to_string(),
            "hooks": {
                item.cli: true
            }
        });
        return serde_json::to_string_pretty(&preview).unwrap_or_default();
    }
    let handler = handler(&command(exe, &item, definition));
    let value = match definition.hook.install.shape {
        HooksShape::TopLevelKey(_) if matcher.is_none() => Value::Array(vec![handler]),
        _ => Value::Array(vec![group_with(matcher, handler)]),
    };
    let fragment = serde_json::json!({ item.event: value });
    serde_json::to_string_pretty(&fragment).unwrap_or_default()
}

fn event_value<'a>(
    root: &'a Map<String, Value>,
    definition: &AgentDefinition,
    file: &Path,
    event: &str,
) -> Result<Option<&'a Value>, io::Error> {
    let container = match definition.hook.install.shape {
        HooksShape::HooksKey => HOOKS_KEY,
        HooksShape::TopLevelKey(name) => name,
        HooksShape::ManagedScript { .. } => return Ok(None),
    };
    let Some(node) = root.get(container) else {
        return Ok(None);
    };
    let events = node
        .as_object()
        .ok_or_else(|| invalid(file, &format!("的 {container} 不是对象")))?;
    Ok(events.get(event))
}

pub fn install(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
) -> Result<Outcome, io::Error> {
    match definition.hook.install.shape {
        HooksShape::HooksKey => hooks_key_install(definition, file, exe),
        HooksShape::TopLevelKey(name) => top_level_key_install(definition, file, exe, name),
        HooksShape::ManagedScript { marker, template } => {
            managed_script_install(definition, file, exe, marker, template)
        }
    }
}

pub fn uninstall(definition: &AgentDefinition, file: &Path) -> Result<Outcome, io::Error> {
    match definition.hook.install.shape {
        HooksShape::HooksKey => hooks_key_uninstall(definition, file),
        HooksShape::TopLevelKey(name) => top_level_key_uninstall(file, name),
        HooksShape::ManagedScript { marker, .. } => {
            managed_script_uninstall(definition, file, marker)
        }
    }
}

pub(crate) fn install_entry(
    definition: &AgentDefinition,
    file: &Path,
    entry: HookEntry,
    exe: &Path,
) -> Result<Outcome, io::Error> {
    let item = find_entry(definition, entry)?;
    match definition.hook.install.shape {
        HooksShape::HooksKey => hooks_key_install_entries(definition, file, exe, &[item]),
        HooksShape::TopLevelKey(key) => {
            top_level_key_install_entry(definition, file, exe, key, &item)
        }
        HooksShape::ManagedScript { marker, template } => {
            managed_script_install_entry(definition, file, exe, &item, marker, template)
        }
    }
}

pub(crate) fn uninstall_entry(
    definition: &AgentDefinition,
    file: &Path,
    entry: HookEntry,
) -> Result<Outcome, io::Error> {
    let item = find_entry(definition, entry)?;
    match definition.hook.install.shape {
        HooksShape::HooksKey => hooks_key_uninstall_entries(definition, file, &[item]),
        HooksShape::TopLevelKey(key) => top_level_key_uninstall_entry(definition, file, key, &item),
        HooksShape::ManagedScript { marker, template } => {
            managed_script_uninstall_entry(definition, file, &item, marker, template)
        }
    }
}

fn find_entry(definition: &AgentDefinition, entry: HookEntry) -> Result<Entry, io::Error> {
    definition
        .hook
        .install
        .entries
        .iter()
        .find(|(_, _, listed)| *listed == entry)
        .map(|(event, matcher, listed)| Entry {
            event: event_name(*event),
            matcher: *matcher,
            cli: entry_cli(*listed),
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} 不支持 hook 条目 {}",
                    definition.identity.cli_name,
                    entry.key()
                ),
            )
        })
}

fn hooks_key_install(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
) -> Result<Outcome, io::Error> {
    let all = entries(definition);
    hooks_key_install_entries(definition, file, exe, &all)
}

fn hooks_key_install_entries(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
    items: &[Entry],
) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let mut hooks = match root.remove(HOOKS_KEY) {
        Some(value) => value
            .as_object()
            .cloned()
            .ok_or_else(|| invalid(file, "的 hooks 不是对象"))?,
        None => Map::new(),
    };
    for entry in items {
        let mut groups = hooks
            .get(entry.event)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        groups.retain(|g| !is_our_entry(g, entry, definition));
        groups.push(group_with(
            entry.matcher,
            handler(&command(exe, entry, definition)),
        ));
        hooks.insert(entry.event.to_owned(), Value::Array(groups));
    }
    root.insert(HOOKS_KEY.to_owned(), Value::Object(hooks));
    write_root(file, root)?;
    Ok(Outcome::Written)
}

fn hooks_key_uninstall(definition: &AgentDefinition, file: &Path) -> Result<Outcome, io::Error> {
    let all = entries(definition);
    hooks_key_uninstall_entries(definition, file, &all)
}

fn hooks_key_uninstall_entries(
    definition: &AgentDefinition,
    file: &Path,
    items: &[Entry],
) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let Some(mut hooks) = root.remove(HOOKS_KEY).and_then(|v| v.as_object().cloned()) else {
        return Ok(Outcome::Absent);
    };
    let mut removed = false;
    for entry in items {
        let Some(groups) = hooks.get_mut(entry.event).and_then(Value::as_array_mut) else {
            continue;
        };
        let before = groups.len();
        groups.retain(|g| !is_our_entry(g, entry, definition));
        if groups.len() != before {
            removed = true;
        }
        if groups.is_empty() {
            hooks.remove(entry.event);
        }
    }
    if !removed {
        return Ok(Outcome::Absent);
    }
    if definition.hook.install.keep_empty_hooks_on_uninstall || !hooks.is_empty() {
        root.insert(HOOKS_KEY.to_owned(), Value::Object(hooks));
    }
    write_root(file, root)?;
    Ok(Outcome::Removed)
}

fn top_level_key_install(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
    key: &str,
) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let mut events = Map::new();
    for entry in entries(definition) {
        let handler = handler(&command(exe, &entry, definition));
        let value = match entry.matcher {
            Some(matcher) => serde_json::json!([{
                "matcher": matcher,
                "hooks": [handler],
            }]),
            None => Value::Array(vec![handler]),
        };
        events.insert(entry.event.to_owned(), value);
    }
    root.insert(key.to_owned(), Value::Object(events));
    write_root(file, root)?;
    Ok(Outcome::Written)
}

fn top_level_key_install_entry(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
    key: &str,
    entry: &Entry,
) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let mut events = match root.remove(key) {
        Some(value) => value
            .as_object()
            .cloned()
            .ok_or_else(|| invalid(file, &format!("的 {key} 不是对象")))?,
        None => Map::new(),
    };
    let mut list = match events.get(entry.event) {
        Some(value) => value
            .as_array()
            .cloned()
            .ok_or_else(|| invalid(file, &format!("的 {key}.{} 不是数组", entry.event)))?,
        None => Vec::new(),
    };
    list.retain(|g| !is_our_entry(g, entry, definition));
    let h = handler(&command(exe, entry, definition));
    let node = match entry.matcher {
        Some(matcher) => group_with(Some(matcher), h),
        None => h,
    };
    list.push(node);
    events.insert(entry.event.to_owned(), Value::Array(list));
    root.insert(key.to_owned(), Value::Object(events));
    write_root(file, root)?;
    Ok(Outcome::Written)
}

fn top_level_key_uninstall(file: &Path, key: &str) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    if root.remove(key).is_none() {
        return Ok(Outcome::Absent);
    }
    write_root(file, root)?;
    Ok(Outcome::Removed)
}

fn top_level_key_uninstall_entry(
    definition: &AgentDefinition,
    file: &Path,
    key: &str,
    entry: &Entry,
) -> Result<Outcome, io::Error> {
    let mut root = read_object(file)?;
    let Some(mut events) = root.remove(key).and_then(|v| v.as_object().cloned()) else {
        return Ok(Outcome::Absent);
    };
    let Some(list) = events.get_mut(entry.event).and_then(Value::as_array_mut) else {
        return Ok(Outcome::Absent);
    };
    let before = list.len();
    list.retain(|g| !is_our_entry(g, entry, definition));
    if list.len() == before {
        return Ok(Outcome::Absent);
    }
    if list.is_empty() {
        events.remove(entry.event);
    }
    if definition.hook.install.keep_empty_hooks_on_uninstall || !events.is_empty() {
        root.insert(key.to_owned(), Value::Object(events));
    }
    write_root(file, root)?;
    Ok(Outcome::Removed)
}

struct ManagedHeader {
    exe: String,
    hooks: BTreeMap<String, bool>,
}

fn managed_markers(marker: &str) -> (String, String) {
    (format!("/* {marker}:begin"), format!("{marker}:end */"))
}

fn split_managed_script<'a>(
    file: &Path,
    text: &'a str,
    marker: &str,
) -> Result<(String, &'a str), io::Error> {
    let (begin, end) = managed_markers(marker);
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return Err(invalid(file, "缺少托管标记"));
    };
    if first.trim_end_matches(['\r', '\n']) != begin {
        return Err(invalid(file, "缺少托管标记"));
    }
    let mut json_lines = Vec::new();
    let mut end_offset = None;
    let mut offset = first.len();
    for line in lines {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == begin {
            return Err(invalid(file, "托管标记重复"));
        }
        if trimmed == end {
            if end_offset.is_some() {
                return Err(invalid(file, "托管标记重复"));
            }
            offset += line.len();
            end_offset = Some(offset);
            continue;
        }
        if end_offset.is_none() {
            json_lines.push(trimmed);
        }
        offset += line.len();
    }
    let Some(body_start) = end_offset else {
        return Err(invalid(file, "托管标记不成对"));
    };
    Ok((json_lines.join("\n"), &text[body_start..]))
}

fn parse_managed_header(
    definition: &AgentDefinition,
    file: &Path,
    text: &str,
    marker: &str,
) -> Result<ManagedHeader, io::Error> {
    let (json_text, _) = split_managed_script(file, text, marker)?;
    let root: Value =
        serde_json::from_str(&json_text).map_err(|e| invalid(file, &e.to_string()))?;
    let obj = root
        .as_object()
        .ok_or_else(|| invalid(file, "托管配置头不是 JSON 对象"))?;
    let exe = obj
        .get("exe")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(file, "托管配置头缺少有效 exe 字段"))?
        .to_owned();
    let hooks_obj = obj
        .get("hooks")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid(file, "托管配置头缺少 hooks 对象"))?;
    let expected: Vec<&str> = entries(definition).into_iter().map(|e| e.cli).collect();
    let mut hooks = BTreeMap::new();
    for key in &expected {
        let value = hooks_obj
            .get(*key)
            .ok_or_else(|| invalid(file, &format!("托管配置头 hooks 缺少 {key}")))?;
        let enabled = value
            .as_bool()
            .ok_or_else(|| invalid(file, &format!("托管配置头 hooks.{key} 不是布尔值")))?;
        hooks.insert((*key).to_owned(), enabled);
    }
    if hooks_obj.len() != expected.len() {
        return Err(invalid(file, "托管配置头 hooks 含未知条目"));
    }
    Ok(ManagedHeader { exe, hooks })
}

fn read_managed_header(
    definition: &AgentDefinition,
    file: &Path,
    marker: &str,
) -> Result<Option<ManagedHeader>, io::Error> {
    match fs::read_to_string(file) {
        Ok(text) => parse_managed_header(definition, file, &text, marker).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn strip_template_header<'a>(template: &'a str, marker: &str) -> &'a str {
    let (begin, end) = managed_markers(marker);
    let mut lines = template.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return template;
    };
    if first.trim_end_matches(['\r', '\n']) != begin {
        return template;
    }
    let mut offset = first.len();
    for line in lines {
        offset += line.len();
        if line.trim_end_matches(['\r', '\n']) == end {
            return &template[offset..];
        }
    }
    template
}

fn render_managed_script(
    marker: &str,
    exe: &str,
    hooks: &BTreeMap<String, bool>,
    body: &str,
) -> Result<String, io::Error> {
    let header = serde_json::json!({
        "exe": exe,
        "hooks": hooks,
    });
    let json_text = serde_json::to_string_pretty(&header)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let (begin, end) = managed_markers(marker);
    let mut out = format!("{begin}\n{json_text}\n{end}\n");
    out.push_str(body);
    Ok(out)
}

fn managed_script_install(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
    marker: &str,
    template: &str,
) -> Result<Outcome, io::Error> {
    let _ = read_managed_header(definition, file, marker)?;
    let hooks: BTreeMap<String, bool> = entries(definition)
        .into_iter()
        .map(|e| (e.cli.to_owned(), true))
        .collect();
    let body = strip_template_header(template, marker);
    let content = render_managed_script(marker, &exe.display().to_string(), &hooks, body)?;
    write_atomic(file, &content)?;
    Ok(Outcome::Written)
}

fn managed_script_install_entry(
    definition: &AgentDefinition,
    file: &Path,
    exe: &Path,
    entry: &Entry,
    marker: &str,
    template: &str,
) -> Result<Outcome, io::Error> {
    let existing = read_managed_header(definition, file, marker)?;
    let mut hooks = existing.map_or_else(
        || {
            entries(definition)
                .into_iter()
                .map(|e| (e.cli.to_owned(), false))
                .collect()
        },
        |h| h.hooks,
    );
    hooks.insert(entry.cli.to_owned(), true);
    let body = strip_template_header(template, marker);
    let content = render_managed_script(marker, &exe.display().to_string(), &hooks, body)?;
    write_atomic(file, &content)?;
    Ok(Outcome::Written)
}

fn managed_script_uninstall(
    definition: &AgentDefinition,
    file: &Path,
    marker: &str,
) -> Result<Outcome, io::Error> {
    if read_managed_header(definition, file, marker)?.is_none() {
        return Ok(Outcome::Absent);
    }
    fs::remove_file(file)?;
    Ok(Outcome::Removed)
}

fn managed_script_uninstall_entry(
    definition: &AgentDefinition,
    file: &Path,
    entry: &Entry,
    marker: &str,
    template: &str,
) -> Result<Outcome, io::Error> {
    let Some(mut header) = read_managed_header(definition, file, marker)? else {
        return Ok(Outcome::Absent);
    };
    if !header.hooks.get(entry.cli).copied().unwrap_or(false) {
        return Ok(Outcome::Absent);
    }
    header.hooks.insert(entry.cli.to_owned(), false);
    if header.hooks.values().all(|&enabled| !enabled) {
        fs::remove_file(file)?;
        return Ok(Outcome::Removed);
    }
    let body = strip_template_header(template, marker);
    let content = render_managed_script(marker, &header.exe, &header.hooks, body)?;
    write_atomic(file, &content)?;
    Ok(Outcome::Removed)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;
    use tempfile::tempdir;

    use super::*;
    use crate::Agent;

    fn exe() -> PathBuf {
        PathBuf::from("C:\\tools\\forge.exe")
    }

    fn claude_group_text(file: &Path, event: &str) -> Value {
        let text = fs::read_to_string(file).expect("落点文件应存在");
        let root: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        root["hooks"][event].clone()
    }

    #[test]
    fn outcome_display_strings_unchanged() {
        assert_eq!(Outcome::Written.to_string(), "hook 配置已写入");
        assert_eq!(Outcome::Removed.to_string(), "hook 配置已移除");
        assert_eq!(Outcome::Absent.to_string(), "无本应用 hook 条目，无需处理");
    }

    #[test]
    fn command_is_quoted_exe_absolute_path_with_agent_flag() {
        let definition = Agent::ClaudeCode.definition();
        let entry = Entry {
            event: "Stop",
            matcher: None,
            cli: "stop",
        };
        assert_eq!(
            command(&exe(), &entry, definition),
            "\"C:\\tools\\forge.exe\" hook stop --agent claude"
        );
    }

    #[cfg(windows)]
    fn codex_entry() -> Entry {
        Entry {
            event: "PreToolUse",
            matcher: Some("mcp__forge__.*"),
            cli: "pre-tool-use",
        }
    }

    #[cfg(windows)]
    fn powershell_verdict(command_line: &str) -> String {
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg(format!(
                "{command_line}\nif ($?) {{ exit 0 }}\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\nexit 1"
            ))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("应能启动 powershell");
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    #[cfg(windows)]
    #[test]
    fn codex_command_on_windows_uses_powershell_call_operator() {
        assert_eq!(
            command(&exe(), &codex_entry(), Agent::Codex.definition()),
            "& \"C:\\tools\\forge.exe\" hook pre-tool-use --agent codex"
        );
        assert_eq!(
            command(&exe(), &codex_entry(), Agent::ClaudeCode.definition()),
            "\"C:\\tools\\forge.exe\" hook pre-tool-use --agent claude"
        );
    }

    #[cfg(windows)]
    #[test]
    fn codex_command_parses_in_powershell_while_quoted_exe_does_not() {
        let exe = std::env::current_exe().expect("测试二进制路径");
        let command_line = command(&exe, &codex_entry(), Agent::Codex.definition());
        assert!(
            !powershell_verdict(&command_line).contains("ParserError"),
            "Codex 在 Windows 上以 PowerShell 执行 hook，命令必须可解析"
        );
        let quoted = format!("\"{}\" hook pre-tool-use --agent codex", exe.display());
        assert!(
            powershell_verdict(&quoted).contains("ParserError"),
            "对照：引号可执行路径在 PowerShell 下不可解析"
        );
    }

    #[test]
    fn claude_pre_tool_use_group_shape() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let definition = Agent::ClaudeCode.definition();
        let matcher = entries(definition)[0].matcher;
        hooks_key_install(definition, &file, &exe()).expect("安装应成功");
        let group = claude_group_text(&file, "PreToolUse");
        let groups = group.as_array().expect("事件应为组数组");
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0]["matcher"],
            Value::String(matcher.expect("PreToolUse 应带 matcher").to_owned())
        );
        let handlers = groups[0]["hooks"].as_array().expect("hooks 数组");
        assert_eq!(handlers.len(), 1);
        assert_eq!(handlers[0]["type"], "command");
        assert_eq!(handlers[0]["timeout"], json!(TIMEOUT));
        assert_eq!(
            handlers[0]["command"],
            Value::String("\"C:\\tools\\forge.exe\" hook pre-tool-use --agent claude".to_owned())
        );
    }

    #[test]
    fn claude_other_events_are_matcher_less_groups() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("settings.json");
        let definition = Agent::ClaudeCode.definition();
        hooks_key_install(definition, &file, &exe()).expect("安装应成功");
        for event in ["SubagentStart", "SubagentStop", "Stop"] {
            let groups = claude_group_text(&file, event)
                .as_array()
                .cloned()
                .expect("事件应为组数组");
            assert_eq!(groups.len(), 1, "{event} 应恰有一组");
            assert!(groups[0].get("matcher").is_none(), "{event} 不应带 matcher");
            assert_eq!(
                groups[0]["hooks"][0]["command"],
                Value::String(format!(
                    "\"C:\\tools\\forge.exe\" hook {} --agent claude",
                    match event {
                        "SubagentStart" => "worker-start",
                        "SubagentStop" => "worker-stop",
                        _ => "stop",
                    }
                ))
            );
        }
    }

    #[test]
    fn top_level_key_shapes_match_official_contract() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("hooks.json");
        let definition = Agent::Antigravity.definition();
        let HooksShape::TopLevelKey(key) = definition.hook.install.shape else {
            panic!("该应用应为顶层键形状");
        };
        let matcher = entries(definition)[0].matcher;
        top_level_key_install(definition, &file, &exe(), key).expect("安装应成功");
        let text = fs::read_to_string(&file).expect("落点文件应存在");
        let root: Value = serde_json::from_str(&text).expect("应为合法 JSON");
        let forge = &root[key];
        assert!(forge.is_object(), "顶层键应为事件映射");
        let pre = forge["PreToolUse"].as_array().expect("PreToolUse 应为数组");
        assert_eq!(pre.len(), 1);
        assert_eq!(
            pre[0]["matcher"],
            Value::String(matcher.expect("PreToolUse 应带 matcher").to_owned())
        );
        assert_eq!(
            pre[0]["hooks"][0]["command"],
            Value::String("\"C:\\tools\\forge.exe\" hook pre-tool-use --agent agy".to_owned())
        );
        for (event, cli) in [("SessionStart", "worker-start"), ("Stop", "stop")] {
            let handlers = forge[event].as_array().expect("直接 handler 数组");
            assert_eq!(handlers.len(), 1, "{event} 应为直接 handler 数组");
            assert!(
                handlers[0].get("matcher").is_none(),
                "{event} 不应带 matcher"
            );
            assert_eq!(
                handlers[0]["command"],
                Value::String(format!("\"C:\\tools\\forge.exe\" hook {cli} --agent agy"))
            );
        }
        assert!(forge.get("SubagentStop").is_none(), "worker-stop 不挂载");
    }

    #[test]
    fn validate_handles_missing_whitespace_and_rejects_malformed() {
        let dir = tempdir().expect("临时目录");
        let definition = Agent::Codex.definition();
        let missing = dir.path().join("missing.json");
        validate(definition, &missing).expect("不存在按空对象放行");

        let blank = dir.path().join("blank.json");
        fs::write(&blank, "  \n\t ").expect("写空白文件");
        validate(definition, &blank).expect("空白按空对象放行");

        let broken = dir.path().join("broken.json");
        fs::write(&broken, "{broken").expect("写损坏 JSON");
        assert_eq!(
            validate(definition, &broken).expect_err("应报错").kind(),
            io::ErrorKind::InvalidData
        );

        let not_obj = dir.path().join("array.json");
        fs::write(&not_obj, "[]").expect("写数组");
        assert_eq!(
            validate(definition, &not_obj).expect_err("应报错").kind(),
            io::ErrorKind::InvalidData
        );

        let hooks_not_obj = dir.path().join("hooks_arr.json");
        fs::write(&hooks_not_obj, r#"{"hooks":[]}"#).expect("写非法 hooks");
        assert_eq!(
            validate(definition, &hooks_not_obj)
                .expect_err("应报错")
                .kind(),
            io::ErrorKind::InvalidData
        );

        let event_not_arr = dir.path().join("event_obj.json");
        fs::write(&event_not_arr, r#"{"hooks":{"Stop":{}}}"#).expect("写非法 event");
        assert_eq!(
            validate(definition, &event_not_arr)
                .expect_err("应报错")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn codex_uninstall_empty_keeps_empty_hooks_object() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("hooks.json");
        let definition = Agent::Codex.definition();
        assert_eq!(
            install(definition, &file, &exe()).expect("安装"),
            Outcome::Written
        );
        assert_eq!(
            uninstall(definition, &file).expect("卸载"),
            Outcome::Removed
        );
        let after: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读文件")).expect("合法 JSON");
        assert_eq!(after, json!({ "hooks": {} }));
    }

    const TEST_MARKER: &str = "forge-studio:managed-hook";
    const TEST_TEMPLATE: &str = "/* forge-studio:managed-hook:begin\n{\"exe\":\"\",\"hooks\":{\"pre-tool-use\":false,\"worker-start\":false,\"worker-stop\":false,\"stop\":false}}\nforge-studio:managed-hook:end */\nexport default function () {}\n";

    fn managed_definition(template: &'static str) -> AgentDefinition {
        let mut def = *Agent::ClaudeCode.definition();
        def.hook.install.shape = HooksShape::ManagedScript {
            marker: TEST_MARKER,
            template,
        };
        def
    }

    #[test]
    fn managed_script_entry_toggles_and_cleanup_on_all_off() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("forge.ts");
        let def = managed_definition(TEST_TEMPLATE);

        validate(&def, &file).expect("缺失文件校验应放行");
        assert_eq!(installed_entries(&def, &file).expect("读回"), Vec::new());
        assert_eq!(external_entries(&def, &file).expect("外部"), Vec::new());
        assert_eq!(uninstall(&def, &file).expect("卸载缺失"), Outcome::Absent);
        assert_eq!(
            uninstall_entry(&def, &file, HookEntry::Stop).expect("单条卸载缺失"),
            Outcome::Absent
        );

        assert_eq!(
            install_entry(&def, &file, HookEntry::PreToolUse, &exe()).expect("单条安装"),
            Outcome::Written
        );
        assert_eq!(
            installed_entries(&def, &file).expect("读回"),
            vec![HookEntry::PreToolUse]
        );
        let text = fs::read_to_string(&file).expect("读脚本");
        assert!(text.starts_with("/* forge-studio:managed-hook:begin\n"));
        assert!(text.ends_with("export default function () {}\n"));
        assert!(
            !dir.path()
                .join(format!(".forge.ts.tmp-{}", std::process::id()))
                .exists()
        );

        assert_eq!(
            install_entry(&def, &file, HookEntry::Stop, &exe()).expect("再装一条"),
            Outcome::Written
        );
        assert_eq!(
            installed_entries(&def, &file).expect("读回"),
            vec![HookEntry::PreToolUse, HookEntry::Stop]
        );

        assert_eq!(
            uninstall_entry(&def, &file, HookEntry::PreToolUse).expect("单条卸载"),
            Outcome::Removed
        );
        assert_eq!(
            uninstall_entry(&def, &file, HookEntry::PreToolUse).expect("重复卸载"),
            Outcome::Absent
        );
        assert!(file.exists(), "仍有启用条目时文件应保留");
        assert_eq!(
            installed_entries(&def, &file).expect("读回"),
            vec![HookEntry::Stop]
        );

        assert_eq!(
            uninstall_entry(&def, &file, HookEntry::Stop).expect("卸载最后一条"),
            Outcome::Removed
        );
        assert!(!file.exists(), "全部条目关闭后托管文件应被物理删除");
    }

    #[test]
    fn managed_script_full_install_preview_and_uninstall() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("forge.ts");
        let def = managed_definition(TEST_TEMPLATE);

        assert_eq!(
            install(&def, &file, &exe()).expect("全量安装"),
            Outcome::Written
        );
        assert_eq!(
            installed_entries(&def, &file).expect("全量读回"),
            HookEntry::ALL.to_vec()
        );
        assert_eq!(
            external_entries(&def, &file).expect("外部应为空"),
            Vec::new()
        );

        let preview: Value =
            serde_json::from_str(&entry_preview(&def, HookEntry::PreToolUse, &exe()))
                .expect("预览应为合法 JSON");
        assert_eq!(
            preview,
            json!({
                "exe": exe().display().to_string(),
                "hooks": { "pre-tool-use": true }
            })
        );

        assert_eq!(uninstall(&def, &file).expect("全量卸载"), Outcome::Removed);
        assert!(!file.exists(), "全量卸载后文件应被删除");
    }

    #[test]
    fn managed_script_refuses_unmarked_and_malformed_files() {
        let dir = tempdir().expect("临时目录");
        let file = dir.path().join("forge.ts");
        let def = managed_definition(TEST_TEMPLATE);

        let cases = [
            "export default function userCustom() {}\n",
            "   \n\t ",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{}}\n",
            "/* forge-studio:managed-hook:begin\n/* forge-studio:managed-hook:begin\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{broken\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n[]\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"\",\"hooks\":{\"pre-tool-use\":true,\"worker-start\":true,\"worker-stop\":true,\"stop\":true}}\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"hooks\":{\"pre-tool-use\":true,\"worker-start\":true,\"worker-stop\":true,\"stop\":true}}\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\"}\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{\"pre-tool-use\":true,\"worker-start\":true,\"worker-stop\":true}}\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{\"pre-tool-use\":\"yes\",\"worker-start\":true,\"worker-stop\":true,\"stop\":true}}\nforge-studio:managed-hook:end */\n",
            "/* forge-studio:managed-hook:begin\n{\"exe\":\"/bin/forge\",\"hooks\":{\"pre-tool-use\":true,\"worker-start\":true,\"worker-stop\":true,\"stop\":true,\"extra\":false}}\nforge-studio:managed-hook:end */\n",
        ];

        for content in cases {
            fs::write(&file, content).expect("写入测试文件");
            assert_eq!(
                validate(&def, &file)
                    .expect_err("validate 应 fail-closed")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                installed_entries(&def, &file)
                    .expect_err("installed_entries 应 fail-closed")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                install(&def, &file, &exe())
                    .expect_err("install 应拒绝覆写")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                install_entry(&def, &file, HookEntry::PreToolUse, &exe())
                    .expect_err("install_entry 应拒绝覆写")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                uninstall(&def, &file)
                    .expect_err("uninstall 应拒绝删除")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                uninstall_entry(&def, &file, HookEntry::PreToolUse)
                    .expect_err("uninstall_entry 应拒绝修改")
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                fs::read_to_string(&file).expect("读取原文件"),
                content,
                "fail-closed 失败后文件内容必须保持零改动"
            );
        }
    }
}
