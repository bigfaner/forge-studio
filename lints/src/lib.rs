pub mod comment_density;
pub mod commit_msg;
pub mod gate_scope;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

pub use comment_density::{
    ByteSpan, COMMENT_DENSITY, CommentStats, check_comment_density, count_comment_lines,
    diagnostic_for_stats,
};
pub use commit_msg::{
    COMMIT_MSG, CommitMsgError, EXPECTED_FORM, FsProbe, PathProbe, check_commit_msg,
    read_first_line, repo_root_from,
};

pub const BOUNDARIES: &str = "crate-boundaries";
pub const EXTERNAL_BOUNDARIES: &str = "external-boundaries";
pub const NORMAL_FEATURES: &str = "forbidden-normal-features";
pub const PROD_NO_TEST_DEPS: &str = "prod-no-test-deps";
pub const WORKSPACE_LINTS: &str = "workspace-lints-inherit";
pub const VERSION_LITERAL: &str = "version-literal-sync";
pub const GITHOOKS_EXEC: &str = "githooks-executable";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub rule: &'static str,
    pub location: String,
    pub message: String,
    pub note: Option<String>,
    pub help: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "error[{}]: {}", self.rule, self.message)?;
        writeln!(f, "  --> {}", self.location)?;
        if let Some(note) = &self.note {
            writeln!(f, "   = note: {note}")?;
        }
        write!(f, "   = help: {}", self.help)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CargoMetadata {
    pub workspace_root: PathBuf,
    pub packages: Vec<PackageMeta>,
    pub workspace_members: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PackageMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    pub manifest_path: PathBuf,
    pub dependencies: Vec<DepMeta>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DepMeta {
    pub name: String,
    pub kind: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
}

/// 未登记的 workspace crate 一出现即判违规。
#[must_use]
pub fn internal_allowed() -> BTreeMap<&'static str, &'static [&'static str]> {
    [
        (
            "forge-cli",
            &[
                "forge-agents",
                "forge-compose",
                "forge-mcp",
                "forge-dispatch",
                "forge-spec",
                "forge-infra",
                "forge-db",
            ][..],
        ),
        (
            "forge-dispatch",
            &[
                "forge-task",
                "forge-spec",
                "forge-project",
                "forge-infra",
                "forge-db",
            ][..],
        ),
        (
            "forge-mcp",
            &[
                "forge-compose",
                "forge-dispatch",
                "forge-spec",
                "forge-task",
                "forge-infra",
                "forge-db",
                "forge-project",
            ][..],
        ),
        (
            "forge-compose",
            &[
                "forge-dispatch",
                "forge-spec",
                "forge-task",
                "forge-infra",
                "forge-db",
                "forge-project",
            ][..],
        ),
        ("forge-agents", &["forge-infra"][..]),
        ("forge-spec", &["forge-infra", "forge-db"][..]),
        ("forge-task", &["forge-infra", "forge-db"][..]),
        ("forge-project", &["forge-infra", "forge-db"][..]),
        (
            "forge-ui",
            &[
                "forge-agents",
                "forge-compose",
                "forge-dispatch",
                "forge-infra",
                "forge-mcp",
                "forge-project",
                "forge-spec",
                "forge-task",
            ][..],
        ),
        ("forge-infra", &[][..]),
        ("forge-db", &[][..]),
        ("forge-lints", &[][..]),
    ]
    .into()
}

/// 键为外部库前缀，值为唯一允许直接依赖它的工作区 crate 集合。
#[must_use]
pub fn external_exclusive() -> BTreeMap<&'static str, &'static [&'static str]> {
    [
        ("rmcp", &["forge-mcp"][..]),
        (
            "rusqlite",
            &[
                "forge-db",
                "forge-dispatch",
                "forge-spec",
                "forge-task",
                "forge-project",
            ][..],
        ),
        ("tokio", &["forge-mcp"][..]),
        ("clap", &["forge-cli"][..]),
    ]
    .into()
}

#[must_use]
pub fn forbidden_normal_features()
-> &'static [(&'static str, &'static str, &'static [&'static str])] {
    &[("forge-mcp", "rmcp", &["transport-child-process"])]
}

#[must_use]
pub fn dev_only_crates() -> &'static [&'static str] {
    &[
        "assert_cmd",
        "fake",
        "faux",
        "insta",
        "mockall",
        "mockito",
        "predicates",
        "pretty_assertions",
        "proptest",
        "quickcheck",
        "rstest",
        "tempfile",
        "wiremock",
    ]
}

pub fn load_metadata(workspace_root: &Path) -> Result<CargoMetadata, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(workspace_root)
        .output()
        .map_err(|err| format!("无法执行 `cargo metadata`：{err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`cargo metadata --no-deps --format-version 1` 执行失败：\n{}",
            stderr.trim()
        ));
    }

    serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("解析 `cargo metadata` JSON 失败：{err}"))
}

#[must_use]
pub fn check_workspace(metadata: &CargoMetadata) -> Vec<Diagnostic> {
    let allowed = internal_allowed();
    let exclusive = external_exclusive();
    let member_ids: BTreeSet<&str> = metadata
        .workspace_members
        .iter()
        .map(String::as_str)
        .collect();

    let mut members: Vec<&PackageMeta> = metadata
        .packages
        .iter()
        .filter(|pkg| member_ids.is_empty() || member_ids.contains(pkg.id.as_str()))
        .collect();
    members.sort_by(|a, b| a.name.cmp(&b.name));

    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    for pkg in members {
        let location = relative(&metadata.workspace_root, &pkg.manifest_path);
        seen.insert(pkg.name.as_str());

        check_lints_inheritance(pkg, &location, &mut out);

        let Some(&allowed_internal) = allowed.get(pkg.name.as_str()) else {
            out.push(Diagnostic {
                rule: BOUNDARIES,
                location,
                message: format!("工作区 crate `{}` 未在架构边界表登记", pkg.name),
                note: Some(format!("当前已登记 crate：{}", join_keys(&allowed))),
                help: format!(
                    "在 lints/src/lib.rs 的 internal_allowed() 中为 `{}` 登记允许的内部依赖后复跑",
                    pkg.name
                ),
            });
            continue;
        };

        check_package_dependencies(
            pkg,
            &location,
            &allowed,
            allowed_internal,
            &exclusive,
            &mut out,
        );

        out.extend(check_version_literal(pkg, &location));
    }

    for &registered in allowed.keys() {
        if !seen.contains(registered) {
            out.push(Diagnostic {
                rule: BOUNDARIES,
                location: "Cargo.toml".to_owned(),
                message: format!("架构边界表登记了 `{registered}`，但当前工作区成员中不存在"),
                note: None,
                help: format!(
                    "若 `{registered}` 已移除或重命名，请同步清理 lints/src/lib.rs 中的 internal_allowed()"
                ),
            });
        }
    }

    out
}

/// rmcp 的 `tool_handler(version = …)` 只收字面量，无法引用 `CARGO_PKG_VERSION`，
/// 这里守住它与其 crate 版本恒等；读不到字面量按 fail-closed 报错。
#[must_use]
pub fn check_version_literal(pkg: &PackageMeta, location: &str) -> Vec<Diagnostic> {
    const CRATE: &str = "forge-mcp";
    const SERVER_RS: &str = "src/server.rs";
    if pkg.name != CRATE {
        return Vec::new();
    }
    let server_rs = pkg
        .manifest_path
        .parent()
        .map_or_else(|| PathBuf::from(SERVER_RS), |dir| dir.join(SERVER_RS));
    let source = match fs::read_to_string(&server_rs) {
        Ok(text) => text,
        Err(err) => {
            return vec![Diagnostic {
                rule: VERSION_LITERAL,
                location: location.to_owned(),
                message: format!("无法读取 `{SERVER_RS}` 以校验版本字面量：{err}"),
                note: None,
                help: "确认 forge-mcp 源码布局为 src/server.rs".to_owned(),
            }];
        }
    };
    let Some(literal) = tool_handler_version(&source) else {
        return vec![Diagnostic {
            rule: VERSION_LITERAL,
            location: SERVER_RS.to_owned(),
            message: format!("`{CRATE}` 的 `tool_handler(version = \"…\")` 字面量未找到"),
            note: Some("rmcp 宏只收字面量，守卫依赖该字面量在场".to_owned()),
            help: format!("恢复 `tool_handler(…, version = \"{}\")` 写法", pkg.version),
        }];
    };
    if literal == pkg.version {
        return Vec::new();
    }
    vec![Diagnostic {
        rule: VERSION_LITERAL,
        location: SERVER_RS.to_owned(),
        message: format!(
            "`{CRATE}` 的 `tool_handler(version = \"{literal}\")` 与 crate 版本 `{}` 不一致",
            pkg.version
        ),
        note: Some(
            "对外面读 `CARGO_PKG_VERSION`，唯 rmcp 的 version 只收字面量；全工作区版本取根 Cargo.toml，递增单独成提交"
                .to_owned(),
        ),
        help: format!(
            "把字面量改回 `\"{}\"`；若确需递增，先改根 Cargo.toml 的 [workspace.package] version 并单独成提交",
            pkg.version
        ),
    }]
}

#[must_use]
pub fn tool_handler_version(source: &str) -> Option<&str> {
    let rest = &source[source.find("tool_handler(")?..];
    let args = &rest[..rest.find(')')?];
    let after_key = &args[args.find("version")?..];
    let value = &after_key[after_key.find('"')? + 1..];
    Some(&value[..value.find('"')?])
}

fn check_lints_inheritance(pkg: &PackageMeta, location: &str, out: &mut Vec<Diagnostic>) {
    match fs::read_to_string(&pkg.manifest_path) {
        Ok(text) => {
            if !inherits_workspace_lints(&text) {
                out.push(Diagnostic {
                    rule: WORKSPACE_LINTS,
                    location: location.to_owned(),
                    message: format!("crate `{}` 未继承工作区 lint 配置", pkg.name),
                    note: None,
                    help: format!("在 {location} 末尾添加 `[lints]\\nworkspace = true`"),
                });
            }
        }
        Err(err) => {
            out.push(Diagnostic {
                rule: WORKSPACE_LINTS,
                location: location.to_owned(),
                message: format!(
                    "无法读取 crate `{}` 清单以校验工作区 lint 继承：{err}",
                    pkg.name
                ),
                note: None,
                help: format!("确认 {location} 存在且为合法 UTF-8 文件"),
            });
        }
    }
}

fn check_package_dependencies(
    pkg: &PackageMeta,
    location: &str,
    allowed: &BTreeMap<&'static str, &'static [&'static str]>,
    allowed_internal: &[&str],
    exclusive: &BTreeMap<&'static str, &'static [&'static str]>,
    out: &mut Vec<Diagnostic>,
) {
    for dep in &pkg.dependencies {
        let dep_kind = dep_section_label(dep.kind.as_deref());

        if allowed.contains_key(dep.name.as_str())
            && dep.name != pkg.name
            && !allowed_internal.contains(&dep.name.as_str())
        {
            out.push(Diagnostic {
                rule: BOUNDARIES,
                location: location.to_owned(),
                message: format!(
                    "`{}` 不允许依赖内部 crate `{}`（位于 [{dep_kind}]）",
                    pkg.name, dep.name
                ),
                note: Some(format!(
                    "`{}` 允许的内部依赖：{}",
                    pkg.name,
                    format_list(allowed_internal)
                )),
                help: format!(
                    "从 {location} 的 [{dep_kind}] 移除 `{}`；若确属架构分层调整，请先更新 lints/src/lib.rs 的 internal_allowed()",
                    dep.name
                ),
            });
        }

        for (&prefix, &owners) in exclusive {
            if matches_crate_prefix(&dep.name, prefix) && !owners.contains(&pkg.name.as_str()) {
                out.push(Diagnostic {
                    rule: EXTERNAL_BOUNDARIES,
                    location: location.to_owned(),
                    message: format!(
                        "`{}` 不允许直接依赖受控外部库 `{}`（位于 [{dep_kind}]）",
                        pkg.name, dep.name
                    ),
                    note: Some(format!(
                        "前缀 `{prefix}` 仅允许由 {} 直接依赖",
                        format_list(owners)
                    )),
                    help: format!(
                        "从 {location} 移除 `{}` 并改由归属层提供抽象接口；若确需变更归属，请先更新 lints/src/lib.rs 的 external_exclusive()",
                        dep.name
                    ),
                });
            }
        }

        if dep.kind.is_none() {
            check_forbidden_normal_features(&pkg.name, dep, location, out);
            check_prod_test_dependencies(&pkg.name, dep, location, out);
        }
    }
}

fn check_prod_test_dependencies(
    pkg_name: &str,
    dep: &DepMeta,
    location: &str,
    out: &mut Vec<Diagnostic>,
) {
    if dev_only_crates().contains(&dep.name.as_str()) {
        out.push(Diagnostic {
            rule: PROD_NO_TEST_DEPS,
            location: location.to_owned(),
            message: format!(
                "`{pkg_name}` 的正式依赖 [dependencies] 禁止引入测试专用库 `{}`",
                dep.name
            ),
            note: Some("测试专用库只能声明在 [dev-dependencies] 中，不得进入正式产物".to_owned()),
            help: format!(
                "将 `{}` 从 {location} 的 [dependencies] 移至 [dev-dependencies]",
                dep.name
            ),
        });
    }

    for feat in &dep.features {
        if is_test_only_feature(feat) {
            out.push(Diagnostic {
                rule: PROD_NO_TEST_DEPS,
                location: location.to_owned(),
                message: format!(
                    "`{pkg_name}` 的正式依赖 `{}` 禁止开启测试专用 feature `{feat}`",
                    dep.name
                ),
                note: Some(
                    "含 test/mock/fake/stub 语义的 feature 只允许在 [dev-dependencies] 启用"
                        .to_owned(),
                ),
                help: format!(
                    "将 `{feat}` 从 {location} 的 [dependencies] 移至 [dev-dependencies]"
                ),
            });
        }
    }
}

fn is_test_only_feature(feature: &str) -> bool {
    let lower = feature.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "test" | "testing" | "mock" | "fake" | "stub"
    ) || lower.starts_with("test-")
        || lower.starts_with("test_")
        || lower.starts_with("mock-")
        || lower.starts_with("mock_")
        || lower.starts_with("fake-")
        || lower.starts_with("fake_")
        || lower.starts_with("stub-")
        || lower.starts_with("stub_")
        || lower.ends_with("-test")
        || lower.ends_with("_test")
        || lower.ends_with("-tests")
        || lower.ends_with("_tests")
}

fn check_forbidden_normal_features(
    pkg_name: &str,
    dep: &DepMeta,
    location: &str,
    out: &mut Vec<Diagnostic>,
) {
    for &(target_crate, target_dep, banned_features) in forbidden_normal_features() {
        if pkg_name != target_crate || dep.name != target_dep {
            continue;
        }
        for feat in &dep.features {
            if !banned_features.contains(&feat.as_str()) {
                continue;
            }
            out.push(Diagnostic {
                rule: NORMAL_FEATURES,
                location: location.to_owned(),
                message: format!(
                    "`{pkg_name}` 的正式依赖 `{}` 禁止开启测试缝 feature `{feat}`",
                    dep.name
                ),
                note: Some("测试专用 feature 只允许声明在 [dev-dependencies] 中".to_owned()),
                help: format!(
                    "将 `{feat}` 从 {location} 的 [dependencies] 移至 [dev-dependencies]"
                ),
            });
        }
    }
}

#[must_use]
pub fn inherits_workspace_lints(manifest_text: &str) -> bool {
    let mut section = String::new();
    for raw_line in manifest_text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inner.trim().clone_into(&mut section);
            continue;
        }
        let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        if section == "lints" && compact == "workspace=true" {
            return true;
        }
        if section.is_empty() && compact == "lints.workspace=true" {
            return true;
        }
    }
    false
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn matches_crate_prefix(dep_name: &str, prefix: &str) -> bool {
    dep_name == prefix
        || dep_name
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('-') || rest.starts_with('_'))
}

fn dep_section_label(kind: Option<&str>) -> &'static str {
    match kind {
        None => "dependencies",
        Some("dev") => "dev-dependencies",
        Some("build") => "build-dependencies",
        Some(_) => "other-dependencies",
    }
}

fn format_list(items: &[&str]) -> String {
    if items.is_empty() {
        "无".to_owned()
    } else {
        items.join(", ")
    }
}

fn join_keys(map: &BTreeMap<&str, &[&str]>) -> String {
    map.keys().copied().collect::<Vec<_>>().join(", ")
}

fn relative(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// `core.hooksPath` 已设而目录内钩子文件无可执行位：git 只在 stderr 打一行 hint 便静默跳过钩子。
pub fn check_githooks_executable(root: &Path) -> Vec<Diagnostic> {
    let Ok(output) = Command::new("git")
        .args(["config", "--get", "core.hooksPath"])
        .current_dir(root)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let hooks_dir = stdout
        .lines()
        .next()
        .map(str::trim)
        .filter(|dir| !dir.is_empty());
    let Some(hooks_dir) = hooks_dir else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(root.join(hooks_dir)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_none_or(|ext| ext != "md"))
        .filter(|path| !is_executable(path))
        .map(|path| Diagnostic {
            rule: GITHOOKS_EXEC,
            location: relative(root, &path),
            message: format!(
                "core.hooksPath 指向 {hooks_dir}，但该钩子文件无可执行位，git 会静默跳过它"
            ),
            note: None,
            help: "git update-index --chmod=+x <该文件>（受保护路径，须用户批准）".to_owned(),
        })
        .collect()
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

#[cfg(all(test, unix))]
mod githooks_tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .is_ok_and(|status| status.success())
    }

    #[test]
    fn hooks_path_set_but_hook_lacks_exec_bit_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            check_githooks_executable(dir.path()).len(),
            0,
            "未设 hooksPath 不检查"
        );
        assert!(git(dir.path(), &["init", "-q"]), "git init 应成功");
        assert!(
            git(dir.path(), &["config", "core.hooksPath", "githooks"]),
            "设 hooksPath 应成功"
        );
        let hooks = dir.path().join("githooks");
        fs::create_dir_all(&hooks).expect("mkdir hooks");
        fs::write(hooks.join("commit-msg"), "#!/bin/sh\n").expect("write hook");
        fs::write(hooks.join("README.md"), "doc").expect("write doc");

        let diagnostics = check_githooks_executable(dir.path());
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].rule, GITHOOKS_EXEC);
        assert!(diagnostics[0].location.ends_with("githooks/commit-msg"));

        fs::set_permissions(hooks.join("commit-msg"), fs::Permissions::from_mode(0o755))
            .expect("chmod");
        assert_eq!(
            check_githooks_executable(dir.path()).len(),
            0,
            "加执行位后不再报"
        );
    }
}
