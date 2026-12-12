//! 架构与代码规范的机械检查。
//!
//! 两类规则：crate 依赖边界读各 crate 的 `Cargo.toml`；源码规则扫 `src/` 下的 Rust 文件。
//! 只依赖标准库，规则表是本文件里的常量，改规则即改代码。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 规则名：crate 依赖边界。
pub const BOUNDARIES: &str = "crate-boundaries";
/// 规则名：源码规则。
pub const SOURCES: &str = "source-rules";

/// 一处违规。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// 规则名。
    pub rule: &'static str,
    /// 位置与说明，形如 `forge-db 依赖了 forge-infra` 或 `forge-mcp/src/lib.rs:3 往标准输出写了非协议内容`。
    pub detail: String,
}

/// 每个 crate 允许依赖的内部 crate。没登记的 crate 一出现就判违规。
#[must_use]
pub fn internal_allowed() -> BTreeMap<&'static str, &'static [&'static str]> {
    [
        (
            "forge-cli",
            &["forge-mcp", "forge-spec", "forge-infra", "forge-db"][..],
        ),
        ("forge-mcp", &["forge-spec", "forge-infra", "forge-db"][..]),
        ("forge-spec", &["forge-infra", "forge-db"][..]),
        ("forge-infra", &[][..]),
        ("forge-db", &[][..]),
    ]
    .into()
}

/// 外部库按依赖名前缀匹配，值是禁止出现它的 crate。
#[must_use]
pub fn external_forbidden() -> BTreeMap<&'static str, &'static [&'static str]> {
    [
        (
            "rmcp",
            &["forge-db", "forge-infra", "forge-spec", "forge-cli"][..],
        ),
        ("rusqlite", &["forge-infra", "forge-mcp", "forge-cli"][..]),
        (
            "tokio",
            &["forge-db", "forge-infra", "forge-spec", "forge-cli"][..],
        ),
        (
            "clap",
            &["forge-db", "forge-infra", "forge-spec", "forge-mcp"][..],
        ),
    ]
    .into()
}

/// 检查 `crates/` 下每个 crate 的依赖边界与工作区 lint 继承。
#[must_use]
pub fn check_crate_boundaries(crates: &Path) -> Vec<Violation> {
    let allowed = internal_allowed();
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    for dir in subdirectories(crates) {
        let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let manifest = read(&dir.join("Cargo.toml"));
        let Some(text) = manifest else {
            continue;
        };
        seen.push(name.to_owned());
        let Some(allowed_deps) = allowed.get(name) else {
            out.push(violation(
                BOUNDARIES,
                format!("{name}: 没在规则表里登记依赖边界"),
            ));
            continue;
        };
        let manifest = parse_manifest(&text);
        if !manifest.inherits_workspace_lints {
            out.push(violation(
                BOUNDARIES,
                format!("{name}: 没用 `[lints] workspace = true` 继承工作区 lint 配置"),
            ));
        }
        for dep in &manifest.dependencies {
            if allowed.contains_key(dep.as_str())
                && dep != name
                && !allowed_deps.contains(&dep.as_str())
            {
                out.push(violation(
                    BOUNDARIES,
                    format!("{name} 依赖了 {dep}，规则不允许"),
                ));
            }
        }
        for (lib, banned_in) in external_forbidden() {
            if banned_in.contains(&name) && manifest.dependencies.iter().any(|d| d.starts_with(lib))
            {
                out.push(violation(
                    BOUNDARIES,
                    format!("{name} 依赖了 {lib}，规则不允许"),
                ));
            }
        }
    }

    for name in allowed.keys() {
        if !seen.iter().any(|s| s == name) {
            out.push(violation(
                BOUNDARIES,
                format!("{name}: 规则表里登记了，但 crates/ 下没有它"),
            ));
        }
    }
    out
}

/// 检查 `crates/` 下各 crate 的 `src/` 源码。
#[must_use]
pub fn check_sources(crates: &Path) -> Vec<Violation> {
    let mut out = Vec::new();
    for dir in subdirectories(crates) {
        let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        for file in rust_files(&dir.join("src")) {
            let rel = relative(&dir, &file);
            let Some(text) = read(&file) else {
                continue;
            };
            for (idx, line) in text.lines().enumerate() {
                for what in source_rule_hits(name, line) {
                    out.push(violation(
                        SOURCES,
                        format!("{name}/{rel}:{} {what}", idx + 1),
                    ));
                }
            }
        }
    }
    out
}

/// 一行源码命中的源码规则。
fn source_rule_hits(crate_name: &str, line: &str) -> Vec<&'static str> {
    let mut hits = Vec::new();
    if crate_name == "forge-infra" {
        let stripped = strip_all(line, "spec.dir");
        let stripped = strip_all(&stripped, "spec.dossier_dir");
        if references_spec_domain(&stripped) {
            hits.push("forge-infra 引用了规格域");
        }
    }
    if crate_name == "forge-db"
        && [
            "forge_home",
            "forge_dirs",
            "project_key",
            "status_machine",
            "DELIVERY_TIERS",
            "rmcp",
        ]
        .iter()
        .any(|token| line.contains(token))
    {
        hits.push("forge-db 含非数据库内容");
    }
    if crate_name == "forge-mcp" && stdout_macro(line).is_some() {
        hits.push("往标准输出写了非协议内容");
    }
    if has_lowercase_error_code(line) {
        hits.push("错误码名不是全大写");
    }
    if line.contains("//")
        && (followed_by_number(line, "任务", false)
            || followed_by_number(line, "bug", true)
            || has_file_line_reference(line))
    {
        hits.push("注释写了任务号、bug 编号或文件行号");
    }
    hits
}

struct Manifest {
    dependencies: Vec<String>,
    inherits_workspace_lints: bool,
}

/// 只认本仓库用到的写法：`[dependencies]`、`[dev-dependencies]`、`[dependencies.<名>]`、`[lints]`。
fn parse_manifest(text: &str) -> Manifest {
    let mut manifest = Manifest {
        dependencies: Vec::new(),
        inherits_workspace_lints: false,
    };
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inner.clone_into(&mut section);
            if let Some(dep) = inner.strip_prefix("dependencies.") {
                manifest.dependencies.push(dep.to_owned());
            }
            continue;
        }
        let dependency_section = section == "dependencies" || section == "dev-dependencies";
        if dependency_section {
            if let Some(name) = line.split(['=', '.']).next() {
                let name = name.trim();
                if is_identifier(name) {
                    manifest.dependencies.push(name.to_owned());
                }
            }
        } else if section == "lints" && line.replace(' ', "") == "workspace=true" {
            manifest.inherits_workspace_lints = true;
        }
    }
    manifest
}

fn violation(rule: &'static str, detail: String) -> Violation {
    Violation { rule, detail }
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// 大小写不敏感地判断整词出现，词边界按标识符字符划分。
fn contains_word_ci(hay: &str, word: &str) -> bool {
    let (h, w) = (hay.as_bytes(), word.as_bytes());
    if w.is_empty() || h.len() < w.len() {
        return false;
    }
    (0..=h.len() - w.len()).any(|i| {
        let before = i == 0 || !is_ident_char(h[i - 1]);
        let end = i + w.len();
        let after = end == h.len() || !is_ident_char(h[end]);
        before && after && h[i..end].eq_ignore_ascii_case(w)
    })
}

/// 是否引用了规格域。只认三种写法：规格域的 crate 或模块名 `forge_spec`、
/// 模块路径 `spec::`、以 `Spec` 开头再接大写字母的类型名（如 `SpecStatus`）。
/// 目录键名常量（如 `SPEC_DIR_KEY`）与普通标识符（如 `spec_dir`）不算。
fn references_spec_domain(line: &str) -> bool {
    let bytes = line.as_bytes();
    if contains_word_ci(line, "forge_spec") {
        return true;
    }
    line.match_indices("spec::")
        .any(|(i, _)| i == 0 || !is_ident_char(bytes[i - 1]))
        || line.match_indices("Spec").any(|(i, _)| {
            (i == 0 || !is_ident_char(bytes[i - 1]))
                && bytes.get(i + 4).is_some_and(u8::is_ascii_uppercase)
        })
}

fn strip_all(hay: &str, needle: &str) -> String {
    hay.replace(needle, "")
}

/// 返回本行写往标准输出的宏名。`eprintln!` 不算。
fn stdout_macro(line: &str) -> Option<&'static str> {
    let bytes = line.as_bytes();
    ["println!", "print!", "dbg!"].into_iter().find(|mac| {
        line.match_indices(mac).any(|(i, _)| {
            let after = &bytes[i + mac.len()..];
            let starts_call = after.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'(');
            (i == 0 || !is_ident_char(bytes[i - 1])) && starts_call
        })
    })
}

/// 关键词后跟可选的井号与数字，如 `任务 42`、`bug #7`。
fn followed_by_number(line: &str, keyword: &str, allow_hash: bool) -> bool {
    let bytes = line.as_bytes();
    line.match_indices(keyword).any(|(i, kw)| {
        let mut rest = &bytes[i + kw.len()..];
        while let Some(&(b' ' | b'\t')) = rest.first() {
            rest = &rest[1..];
        }
        if allow_hash && rest.first() == Some(&b'#') {
            rest = &rest[1..];
        }
        while let Some(&(b' ' | b'\t')) = rest.first() {
            rest = &rest[1..];
        }
        rest.first().is_some_and(u8::is_ascii_digit)
    })
}

fn has_file_line_reference(line: &str) -> bool {
    [".rs:", ".ts:", ".md:"].into_iter().any(|pat| {
        line.match_indices(pat)
            .any(|(i, _)| line[i + pat.len()..].starts_with(|c: char| c.is_ascii_digit()))
    })
}

fn has_lowercase_error_code(line: &str) -> bool {
    let bytes = line.as_bytes();
    line.match_indices("ERR_").any(|(i, _)| {
        let before = i == 0 || !is_ident_char(bytes[i - 1]);
        let lower = bytes
            .get(i + 4..)
            .and_then(|r| r.first())
            .is_some_and(u8::is_ascii_lowercase);
        before && lower
    })
}

fn subdirectories(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// 以 crate 目录为基准的相对路径，统一用正斜杠。
fn relative(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
