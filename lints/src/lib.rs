//! 架构边界机械检查。
//!
//! 源码级规则已交由 `ast-grep`（`lints/rules/*.yml`），依赖合规与死依赖已交由
//! `cargo-deny` 与 `cargo-machete`；本模块仅守住开源工具无法表达的 workspace 边界：
//! 1. 内部 crate 依赖白名单（未登记 crate 一律拒收）；
//! 2. 受控外部库按 crate 隔离（仅检查工作区 crate 直接依赖，不受传递依赖干扰）；
//! 3. 正式依赖禁止启用测试缝 feature；
//! 4. 所有工作区成员必须继承 `[lints] workspace = true`。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

/// 规则 ID：内部 crate 依赖白名单与登记校验。
pub const BOUNDARIES: &str = "crate-boundaries";
/// 规则 ID：受控外部库按 crate 归属隔离。
pub const EXTERNAL_BOUNDARIES: &str = "external-boundaries";
/// 规则 ID：正式依赖禁用测试缝 feature。
pub const NORMAL_FEATURES: &str = "forbidden-normal-features";
/// 规则 ID：正式依赖禁止引入测试专用库或测试专用 feature。
pub const PROD_NO_TEST_DEPS: &str = "prod-no-test-deps";
/// 规则 ID：工作区 lint 继承校验。
pub const WORKSPACE_LINTS: &str = "workspace-lints-inherit";

/// 结构化诊断：与 `rustc`/`clippy` 输出同形，方便人与 agent 精准定位与修复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// 规则 ID。
    pub rule: &'static str,
    /// 相对仓库根的精确文件位置。
    pub location: String,
    /// 一句话说明违规原因。
    pub message: String,
    /// 补充上下文（如当前允许列表）。
    pub note: Option<String>,
    /// 可直接执行的修复指引。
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

/// `cargo metadata --no-deps --format-version 1` 所需的最小子集。
#[derive(Debug, Clone, Deserialize)]
pub struct CargoMetadata {
    /// 工作区根目录绝对路径。
    pub workspace_root: PathBuf,
    /// 工作区内包元数据。
    pub packages: Vec<PackageMeta>,
    /// 工作区成员 package id 列表。
    pub workspace_members: Vec<String>,
}

/// 单个包的元数据。
#[derive(Debug, Clone, Deserialize)]
pub struct PackageMeta {
    /// Cargo package id。
    pub id: String,
    /// 包名。
    pub name: String,
    /// 包清单绝对路径。
    pub manifest_path: PathBuf,
    /// 包声明的直接依赖（含 normal/dev/build 与平台条件依赖，且 `name` 为真实包名）。
    pub dependencies: Vec<DepMeta>,
}

/// 单条依赖声明元数据。
#[derive(Debug, Clone, Deserialize)]
pub struct DepMeta {
    /// 真实依赖包名（即使在 `Cargo.toml` 中重命名，Cargo 仍给出真实包名）。
    pub name: String,
    /// 依赖类型：`None` 为 `[dependencies]`，`"dev"` 为 `[dev-dependencies]`，`"build"` 为 `[build-dependencies]`。
    pub kind: Option<String>,
    /// 该依赖边显式开启的 feature 列表。
    #[serde(default)]
    pub features: Vec<String>,
}

/// 每个工作区 crate 允许直接依赖的内部 crate。未登记的 crate 一出现即判违规。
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
        ("forge-lints", &[][..]),
    ]
    .into()
}

/// 受控外部库前缀白名单：键为依赖名前缀，值为唯一允许直接依赖它的工作区 crate 集合。
#[must_use]
pub fn external_exclusive() -> BTreeMap<&'static str, &'static [&'static str]> {
    [
        ("rmcp", &["forge-mcp"][..]),
        ("rusqlite", &["forge-db", "forge-spec"][..]),
        ("tokio", &["forge-mcp"][..]),
        ("clap", &["forge-cli"][..]),
    ]
    .into()
}

/// 正式依赖（`[dependencies]`）禁止开启的特定 feature 清单：`(workspace_crate, dep_name, banned_features)`。
#[must_use]
pub fn forbidden_normal_features()
-> &'static [(&'static str, &'static str, &'static [&'static str])] {
    &[("forge-mcp", "rmcp", &["transport-child-process"])]
}

/// 仅允许出现在 `[dev-dependencies]` 的测试专用第三方库清单。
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

/// 调用 `cargo metadata --no-deps --format-version 1` 加载工作区精确依赖图。
///
/// # Errors
/// 当 `cargo metadata` 执行失败、退出码非零或输出无法解析为 JSON 时返回可读错误说明。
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

/// 检查整个工作区的依赖边界、受控外部库隔离、正式依赖 feature 与工作区 lint 继承。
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

/// 判断清单文本是否显式声明了 `[lints] workspace = true`（支持行尾注释与单行点号写法）。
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
