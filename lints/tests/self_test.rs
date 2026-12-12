//! 用临时目录搭最小工作区，验证规则该报的能报、不该报的不报。
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use forge_lints::{BOUNDARIES, SOURCES, check_crate_boundaries, check_sources};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// 每个测试独占一个临时目录，测试结束即删。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("forge-lints-selftest-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn crates(&self) -> PathBuf {
        self.0.join("crates")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const KNOWN: [(&str, &[&str]); 5] = [
    (
        "forge-cli",
        &["forge-mcp", "forge-spec", "forge-infra", "forge-db"],
    ),
    ("forge-mcp", &["forge-spec", "forge-infra", "forge-db"]),
    ("forge-spec", &["forge-infra", "forge-db"]),
    ("forge-infra", &[]),
    ("forge-db", &[]),
];

fn manifest(name: &str, deps: &[&str]) -> String {
    let deps: Vec<String> = deps
        .iter()
        .map(|d| format!("{d}.workspace = true"))
        .collect();
    format!(
        "[package]\nname = \"{name}\"\n\n[dependencies]\n{}\n\n[lints]\nworkspace = true\n",
        deps.join("\n")
    )
}

fn write_compliant(s: &Scratch) {
    for (name, deps) in KNOWN {
        s.write(&format!("crates/{name}/Cargo.toml"), &manifest(name, deps));
        s.write(&format!("crates/{name}/src/lib.rs"), "//! 说明\n");
    }
    s.write(
        "crates/forge-infra/src/lib.rs",
        "//! 说明\npub const SPEC_DIR_KEY: &str = \"spec.dir\";\n",
    );
    s.write(
        "crates/forge-mcp/src/lib.rs",
        "//! 说明\nfn f() { eprintln!(\"警告\"); }\nconst GOOD: &str = \"ERR_GOOD\";\n",
    );
}

fn details(violations: &[forge_lints::Violation]) -> Vec<String> {
    violations.iter().map(|v| v.detail.clone()).collect()
}

fn assert_clean(violations: &[forge_lints::Violation]) {
    assert_eq!(violations, &[] as &[forge_lints::Violation], "不该有违规");
}

fn has(details: &[String], fragment: &str) -> bool {
    details.iter().any(|d| d.contains(fragment))
}

#[test]
fn compliant_workspace_has_no_violation() {
    let s = Scratch::new();
    write_compliant(&s);
    assert_clean(&check_crate_boundaries(&s.crates()));
    assert_clean(&check_sources(&s.crates()));
}

#[test]
fn forbidden_internal_and_external_dependencies_are_reported() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write(
        "crates/forge-db/Cargo.toml",
        &manifest("forge-db", &["forge-infra", "rusqlite", "tokio"]),
    );
    s.write(
        "crates/forge-infra/Cargo.toml",
        &manifest("forge-infra", &["rusqlite"]),
    );
    let found = details(&check_crate_boundaries(&s.crates()));
    assert!(has(&found, "forge-db 依赖了 forge-infra"));
    assert!(has(&found, "forge-db 依赖了 tokio"));
    assert!(has(&found, "forge-infra 依赖了 rusqlite"));
    assert!(
        !has(&found, "forge-db 依赖了 rusqlite"),
        "rusqlite 在 forge-db 是允许的"
    );
}

#[test]
fn dev_dependencies_are_checked_too() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write(
        "crates/forge-spec/Cargo.toml",
        "[package]\nname = \"forge-spec\"\n\n[dependencies]\nforge-db.workspace = true\n\n[dev-dependencies]\ntokio = \"1\"\n\n[lints]\nworkspace = true\n",
    );
    assert!(has(
        &details(&check_crate_boundaries(&s.crates())),
        "forge-spec 依赖了 tokio"
    ));
}

#[test]
fn unregistered_and_missing_crates_are_reported() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write(
        "crates/forge-extra/Cargo.toml",
        &manifest("forge-extra", &[]),
    );
    let found = details(&check_crate_boundaries(&s.crates()));
    assert!(has(&found, "forge-extra: 没在规则表里登记"));

    fs::remove_dir_all(s.0.join("crates/forge-mcp")).unwrap();
    let found = details(&check_crate_boundaries(&s.crates()));
    assert!(has(
        &found,
        "forge-mcp: 规则表里登记了，但 crates/ 下没有它"
    ));
}

#[test]
fn crate_without_workspace_lints_is_reported() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write(
        "crates/forge-db/Cargo.toml",
        "[package]\nname = \"forge-db\"\n\n[dependencies]\n",
    );
    assert!(has(
        &details(&check_crate_boundaries(&s.crates())),
        "forge-db: 没用 `[lints] workspace = true`"
    ));
}

#[test]
fn each_source_rule_fires_on_its_own_pattern() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write(
        "crates/forge-infra/src/lib.rs",
        "pub use forge_spec::SpecRow;\npub fn f(s: spec::Status) {}\npub struct SpecMachine;\npub const SPEC_DIR_KEY: &str = \"spec.dir\";\npub fn spec_dir() {}\nfn special() {}\n",
    );
    s.write(
        "crates/forge-db/src/lib.rs",
        "pub const KEY: &str = \"forge_home\";\n",
    );
    s.write(
        "crates/forge-mcp/src/lib.rs",
        "fn a() { println!(\"hi\"); }\nfn b() { print!  (\"x\"); }\nfn c() { dbg!(1); }\nconst E: &str = \"ERR_bad\";\n// 见 service.rs:12，任务 42 修过\n// 修 bug #7\n",
    );
    s.write(
        "crates/forge-spec/src/lib.rs",
        "//! 说明\nfn ok() { eprintln!(\"警告\"); }\nconst GOOD: &str = \"ERR_GOOD\";\n",
    );
    let found = details(&check_sources(&s.crates()));
    assert!(has(
        &found,
        "forge-infra/src/lib.rs:1 forge-infra 引用了规格域"
    ));
    assert!(has(
        &found,
        "forge-infra/src/lib.rs:2 forge-infra 引用了规格域"
    ));
    assert!(has(
        &found,
        "forge-infra/src/lib.rs:3 forge-infra 引用了规格域"
    ));
    assert_eq!(
        found
            .iter()
            .filter(|d| d.contains("forge-infra 引用了规格域"))
            .count(),
        3,
        "目录键名常量、普通标识符与 special 不该报：{found:?}"
    );
    assert!(has(&found, "forge-db/src/lib.rs:1 forge-db 含非数据库内容"));
    for line in [1, 2, 3] {
        assert!(
            found.iter().any(|d| d.starts_with(&format!(
                "forge-mcp/src/lib.rs:{line} 往标准输出写了非协议内容"
            ))),
            "第 {line} 行应判往标准输出写内容"
        );
    }
    assert!(has(&found, "forge-mcp/src/lib.rs:4 错误码名不是全大写"));
    assert!(has(
        &found,
        "forge-mcp/src/lib.rs:5 注释写了任务号、bug 编号或文件行号"
    ));
    assert!(has(
        &found,
        "forge-mcp/src/lib.rs:6 注释写了任务号、bug 编号或文件行号"
    ));
    assert!(
        !found.iter().any(|d| d.contains("forge-spec/")),
        "eprintln! 与 ERR_GOOD 不该报：{found:?}"
    );
}

#[test]
fn source_rules_walk_nested_directories() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write("crates/forge-cli/src/install/mod.rs", "// 见 a.rs:9\n");
    assert!(has(
        &details(&check_sources(&s.crates())),
        "forge-cli/src/install/mod.rs:1 注释写了任务号"
    ));
}

#[test]
fn short_and_empty_lines_do_not_panic() {
    let s = Scratch::new();
    write_compliant(&s);
    s.write("crates/forge-infra/src/lib.rs", "\nx\n//\nspec\nSpec\n.");
    s.write("crates/forge-mcp/src/lib.rs", "\np\nprintln\nprint\n");
    // 单独的 spec、Spec 不是对规格域的引用；不带括号的 println 不是调用
    assert_clean(&check_sources(&s.crates()));
}

#[test]
fn missing_crates_directory_reports_registered_crates_as_absent() {
    let s = Scratch::new();
    let missing: PathBuf = s.0.join("nope");
    assert_eq!(
        check_crate_boundaries(&missing).len(),
        KNOWN.len(),
        "没有 crates/ 目录时，规则表里登记的每个 crate 都算缺席"
    );
    assert_clean(&check_sources(&missing));
    assert_eq!(BOUNDARIES, "crate-boundaries");
    assert_eq!(SOURCES, "source-rules");
}
