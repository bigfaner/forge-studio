//! 验证架构边界检查的每条规则：该报的能报、不该报的不报，且诊断携带可定位的修复指引。

use std::fs;
use std::path::PathBuf;

use forge_lints::{
    BOUNDARIES, ByteSpan, COMMENT_DENSITY, CargoMetadata, CommentStats, DepMeta, Diagnostic,
    EXTERNAL_BOUNDARIES, NORMAL_FEATURES, PROD_NO_TEST_DEPS, PackageMeta, VERSION_LITERAL,
    WORKSPACE_LINTS, check_comment_density, check_workspace, count_comment_lines,
    diagnostic_for_stats, inherits_workspace_lints, tool_handler_version,
};
use tempfile::TempDir;

const REGISTERED: [(&str, &[&str]); 12] = [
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
        ],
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
        ],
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
        ],
    ),
    ("forge-agents", &["forge-infra"]),
    (
        "forge-dispatch",
        &["forge-task", "forge-spec", "forge-infra", "forge-db"],
    ),
    ("forge-spec", &["forge-infra", "forge-db"]),
    ("forge-task", &["forge-infra", "forge-db"]),
    ("forge-project", &["forge-infra", "forge-db"]),
    ("forge-infra", &[]),
    ("forge-db", &[]),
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
        ],
    ),
    ("forge-lints", &[]),
];

struct Fixture {
    dir: TempDir,
    packages: Vec<PackageMeta>,
}

#[cfg(test)]
impl Fixture {
    fn compliant() -> Self {
        let dir = TempDir::new().expect("create tempdir");
        let mut packages = Vec::new();
        for (name, internal_deps) in REGISTERED {
            let rel = if name == "forge-lints" {
                "lints/Cargo.toml".to_owned()
            } else {
                format!("crates/{name}/Cargo.toml")
            };
            let manifest = dir.path().join(&rel);
            fs::create_dir_all(manifest.parent().expect("parent")).expect("mkdir");
            fs::write(
                &manifest,
                "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n",
            )
            .expect("write manifest");
            if name == "forge-mcp" {
                let server_rs = manifest.parent().expect("parent").join("src/server.rs");
                fs::create_dir_all(server_rs.parent().expect("parent")).expect("mkdir src");
                fs::write(
                    &server_rs,
                    "#[tool_handler(router = self.tool_router, name = \"forge\", version = \"0.1.0\")]\n",
                )
                .expect("write server.rs");
            }
            packages.push(PackageMeta {
                id: format!("path+file:///{name}#0.1.0"),
                name: name.to_owned(),
                version: "0.1.0".to_owned(),
                manifest_path: manifest,
                dependencies: internal_deps
                    .iter()
                    .map(|dep| DepMeta {
                        name: (*dep).to_owned(),
                        kind: None,
                        features: Vec::new(),
                    })
                    .collect(),
            });
        }
        Self { dir, packages }
    }

    fn pkg_mut(&mut self, name: &str) -> &mut PackageMeta {
        self.packages
            .iter_mut()
            .find(|p| p.name == name)
            .expect("package exists")
    }

    fn write_manifest(&self, name: &str, text: &str) {
        let pkg = self
            .packages
            .iter()
            .find(|p| p.name == name)
            .expect("package exists");
        fs::write(&pkg.manifest_path, text).expect("write manifest");
    }

    fn metadata(&self) -> CargoMetadata {
        CargoMetadata {
            workspace_root: self.dir.path().to_path_buf(),
            workspace_members: self.packages.iter().map(|p| p.id.clone()).collect(),
            packages: self.packages.clone(),
        }
    }
}

fn rendered(diags: &[Diagnostic]) -> Vec<String> {
    diags.iter().map(ToString::to_string).collect()
}

#[test]
fn compliant_workspace_has_no_diagnostic() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-db").dependencies.push(DepMeta {
        name: "rusqlite".to_owned(),
        kind: None,
        features: Vec::new(),
    });
    f.pkg_mut("forge-mcp").dependencies.push(DepMeta {
        name: "rmcp".to_owned(),
        kind: Some("dev".to_owned()),
        features: vec!["transport-child-process".to_owned()],
    });
    f.pkg_mut("forge-mcp").dependencies.push(DepMeta {
        name: "tokio".to_owned(),
        kind: None,
        features: Vec::new(),
    });
    f.pkg_mut("forge-cli").dependencies.push(DepMeta {
        name: "clap".to_owned(),
        kind: None,
        features: Vec::new(),
    });

    assert_eq!(check_workspace(&f.metadata()), Vec::new());
}

#[test]
fn forge_compose_consumer_edges_are_allowed() {
    let f = Fixture::compliant();
    for name in ["forge-cli", "forge-mcp", "forge-ui"] {
        let pkg = f
            .packages
            .iter()
            .find(|pkg| pkg.name == name)
            .expect("package exists");
        assert!(
            pkg.dependencies
                .iter()
                .any(|dep| dep.name == "forge-compose"),
            "登记清单应含 {name} → forge-compose 建库入口边"
        );
    }
    assert_eq!(check_workspace(&f.metadata()), Vec::new());
}

#[test]
fn forge_compose_dependency_outside_allowlist_is_rejected() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-compose").dependencies.push(DepMeta {
        name: "forge-agents".to_owned(),
        kind: None,
        features: Vec::new(),
    });

    let diags = check_workspace(&f.metadata());
    assert!(diags.iter().any(|d| d.rule == BOUNDARIES
        && d.location == "crates/forge-compose/Cargo.toml"
        && d.message.contains("forge-agents")));
}

#[test]
fn forge_agents_dependency_on_forbidden_internal_crate_is_rejected() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-agents").dependencies.push(DepMeta {
        name: "forge-spec".to_owned(),
        kind: None,
        features: Vec::new(),
    });

    let diags = check_workspace(&f.metadata());
    let text = rendered(&diags).join("\n");
    assert!(diags.iter().any(|d| d.rule == BOUNDARIES
        && d.location == "crates/forge-agents/Cargo.toml"
        && d.message.contains("forge-spec")));
    assert!(text.contains("help:"), "诊断应包含可执行修复指引：{text}");
}
#[test]
fn forge_mcp_dependency_on_forbidden_internal_crate_is_rejected() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-mcp").dependencies.push(DepMeta {
        name: "forge-agents".to_owned(),
        kind: None,
        features: Vec::new(),
    });

    let diags = check_workspace(&f.metadata());
    assert!(diags.iter().any(|d| d.rule == BOUNDARIES
        && d.location == "crates/forge-mcp/Cargo.toml"
        && d.message.contains("forge-agents")));
}

#[test]
fn forge_ui_forge_dispatch_edge_is_allowed() {
    let f = Fixture::compliant();
    let forge_ui = f
        .packages
        .iter()
        .find(|pkg| pkg.name == "forge-ui")
        .expect("forge-ui fixture");
    assert!(
        forge_ui
            .dependencies
            .iter()
            .any(|dep| dep.name == "forge-dispatch"),
        "登记清单应含 forge-ui → forge-dispatch 读面边"
    );
    assert_eq!(check_workspace(&f.metadata()), Vec::new());
}

#[test]
fn forge_ui_dependency_outside_allowlist_is_rejected() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-ui").dependencies.push(DepMeta {
        name: "forge-cli".to_owned(),
        kind: None,
        features: Vec::new(),
    });

    let diags = check_workspace(&f.metadata());
    assert!(diags.iter().any(|d| d.rule == BOUNDARIES
        && d.location == "crates/forge-ui/Cargo.toml"
        && d.message.contains("forge-cli")));
}

#[test]
fn forbidden_internal_and_external_deps_cover_normal_dev_and_build() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-db").dependencies.push(DepMeta {
        name: "forge-infra".to_owned(),
        kind: None,
        features: Vec::new(),
    });
    f.pkg_mut("forge-spec").dependencies.push(DepMeta {
        name: "tokio".to_owned(),
        kind: Some("dev".to_owned()),
        features: Vec::new(),
    });
    f.pkg_mut("forge-infra").dependencies.push(DepMeta {
        name: "rusqlite".to_owned(),
        kind: Some("build".to_owned()),
        features: Vec::new(),
    });

    let diags = check_workspace(&f.metadata());
    let text = rendered(&diags).join("\n");
    assert!(diags.iter().any(|d| d.rule == BOUNDARIES
        && d.location == "crates/forge-db/Cargo.toml"
        && d.message.contains("forge-infra")));
    assert!(diags.iter().any(|d| d.rule == EXTERNAL_BOUNDARIES
        && d.location == "crates/forge-spec/Cargo.toml"
        && d.message.contains("tokio")
        && d.message.contains("dev-dependencies")));
    assert!(diags.iter().any(|d| d.rule == EXTERNAL_BOUNDARIES
        && d.location == "crates/forge-infra/Cargo.toml"
        && d.message.contains("rusqlite")
        && d.message.contains("build-dependencies")));
    assert!(text.contains("help:"), "诊断应包含可执行修复指引：{text}");
}

#[test]
fn normal_test_seam_feature_is_rejected_while_dev_is_allowed() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-mcp").dependencies.push(DepMeta {
        name: "rmcp".to_owned(),
        kind: None,
        features: vec!["transport-child-process".to_owned()],
    });

    let diags = check_workspace(&f.metadata());
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].rule, NORMAL_FEATURES);
    assert_eq!(diags[0].location, "crates/forge-mcp/Cargo.toml");
    assert!(diags[0].message.contains("transport-child-process"));
}

#[test]
fn unregistered_and_missing_workspace_members_are_reported() {
    let mut f = Fixture::compliant();
    let extra_manifest = f.dir.path().join("crates/forge-extra/Cargo.toml");
    fs::create_dir_all(extra_manifest.parent().expect("parent")).expect("mkdir");
    fs::write(&extra_manifest, "[lints]\nworkspace = true\n").expect("write");
    f.packages.push(PackageMeta {
        id: "path+file:///forge-extra#0.1.0".to_owned(),
        name: "forge-extra".to_owned(),
        version: "0.1.0".to_owned(),
        manifest_path: extra_manifest,
        dependencies: Vec::new(),
    });
    f.packages.retain(|p| p.name != "forge-mcp");

    let diags = check_workspace(&f.metadata());
    assert!(
        diags
            .iter()
            .any(|d| d.rule == BOUNDARIES && d.message.contains("forge-extra"))
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == BOUNDARIES && d.message.contains("forge-mcp"))
    );
}

#[test]
fn missing_or_unreadable_workspace_lints_is_fail_closed() {
    let mut f = Fixture::compliant();
    f.write_manifest("forge-db", "[package]\nname = \"forge-db\"\n");
    f.pkg_mut("forge-infra").manifest_path = PathBuf::from(f.dir.path()).join("missing.toml");

    let diags = check_workspace(&f.metadata());
    assert!(
        diags
            .iter()
            .any(|d| d.rule == WORKSPACE_LINTS && d.location == "crates/forge-db/Cargo.toml")
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == WORKSPACE_LINTS && d.location == "missing.toml")
    );
}

#[test]
fn inherits_workspace_lints_handles_comments_tabs_and_dotted_keys() {
    assert!(inherits_workspace_lints(
        "[lints] # 继承工作区\nworkspace\t= true # 注释\n"
    ));
    assert!(inherits_workspace_lints(
        "lints.workspace = true\n\n[package]\nname = \"a\"\n"
    ));
    assert!(!inherits_workspace_lints(
        "[package]\nname = \"a\"\nlints.workspace = true\n"
    ));
    assert!(!inherits_workspace_lints("[lints]\n# workspace = true\n"));
    assert!(!inherits_workspace_lints("[package]\nname = \"a\"\n"));
}

#[test]
fn prod_dependencies_reject_test_only_crates_and_features_while_dev_allowed() {
    let mut f = Fixture::compliant();
    f.pkg_mut("forge-db").dependencies.push(DepMeta {
        name: "tempfile".to_owned(),
        kind: None,
        features: Vec::new(),
    });
    f.pkg_mut("forge-spec").dependencies.push(DepMeta {
        name: "forge-infra".to_owned(),
        kind: None,
        features: vec!["test-utils".to_owned()],
    });
    f.pkg_mut("forge-infra").dependencies.push(DepMeta {
        name: "tempfile".to_owned(),
        kind: Some("dev".to_owned()),
        features: vec!["test-utils".to_owned()],
    });

    let diags = check_workspace(&f.metadata());
    assert!(diags.iter().any(|d| d.rule == PROD_NO_TEST_DEPS
        && d.location == "crates/forge-db/Cargo.toml"
        && d.message.contains("tempfile")));
    assert!(diags.iter().any(|d| d.rule == PROD_NO_TEST_DEPS
        && d.location == "crates/forge-spec/Cargo.toml"
        && d.message.contains("test-utils")));
    assert!(
        !diags
            .iter()
            .any(|d| d.location == "crates/forge-infra/Cargo.toml")
    );
}

#[test]
fn tool_handler_version_literal_must_equal_crate_version() {
    assert_eq!(
        tool_handler_version(
            "#[tool_handler(router = self.tool_router, name = \"forge\", version = \"0.5.0\")]\nimpl S {}"
        ),
        Some("0.5.0")
    );
    assert_eq!(tool_handler_version("fn tool_handler() {}"), None);
    assert_eq!(
        tool_handler_version("#[tool_handler(router = r, name = \"forge\")]"),
        None
    );

    let mut f = Fixture::compliant();
    let server_rs = f
        .pkg_mut("forge-mcp")
        .manifest_path
        .parent()
        .expect("parent")
        .join("src/server.rs");
    fs::write(
        &server_rs,
        "#[tool_handler(router = self.tool_router, name = \"forge\", version = \"0.6.0\")]\n",
    )
    .expect("bump literal");
    let lines = rendered(&check_workspace(&f.metadata()));
    assert!(
        lines
            .iter()
            .any(|d| d.contains(VERSION_LITERAL) && d.contains("0.6.0")),
        "字面量与 crate 版本不一致应报 version-literal-sync：{lines:?}"
    );
    assert!(
        lines.iter().any(|d| d.contains("递增单独成提交")),
        "诊断应给出修法：{lines:?}"
    );

    fs::write(&server_rs, "impl ForgeServer {}\n").expect("drop literal");
    let lines = rendered(&check_workspace(&f.metadata()));
    assert!(
        lines.iter().any(|d| d.contains("字面量未找到")),
        "字面量缺席应 fail-closed：{lines:?}"
    );
}

#[test]
fn comment_density_threshold_and_trailing_comment_semantics() {
    let text = "// pure comment\nlet x = 1; // trailing ignored\n\nlet y = 2;\n";
    let first_end = text.find('\n').expect("newline");
    let trail_start = text.find("// trailing").expect("trailing");
    let trail_end = text[trail_start..]
        .find('\n')
        .map_or(text.len(), |offset| trail_start + offset);
    let stats = count_comment_lines(
        text,
        &[
            ByteSpan {
                start: 0,
                end: first_end,
            },
            ByteSpan {
                start: trail_start,
                end: trail_end,
            },
        ],
    );
    assert_eq!(
        stats,
        CommentStats {
            comment_lines: 1,
            non_empty_lines: 3,
        }
    );
    assert_eq!(stats.max_allowed(), 1);
    assert!(diagnostic_for_stats("crates/demo/src/lib.rs", stats).is_none());

    let over = CommentStats {
        comment_lines: 2,
        non_empty_lines: 39,
    };
    let diag = diagnostic_for_stats("crates/demo/src/lib.rs", over).expect("should report");
    assert_eq!(diag.rule, COMMENT_DENSITY);
    assert!(diag.message.contains("超过上限 1"));

    let exact_five_percent = CommentStats {
        comment_lines: 2,
        non_empty_lines: 40,
    };
    assert!(diagnostic_for_stats("crates/demo/src/lib.rs", exact_five_percent).is_none());
}

#[test]
fn comment_density_end_to_end_ignores_strings_and_catches_doc_comment_bloat() {
    let dir = TempDir::new().expect("tempdir");
    let ok_file = dir.path().join("crates/demo/src/ok.rs");
    let bad_file = dir.path().join("crates/demo/src/bad.rs");
    fs::create_dir_all(ok_file.parent().expect("parent")).expect("mkdir");
    fs::write(
        &ok_file,
        "// 唯一必要说明\npub const URL: &str = \"https://example.com//not-a-comment\";\npub const RAW: &str = r#\"/* not a comment */\"#;\npub fn value() -> i32 { 1 } // 尾随注释不计\n",
    )
    .expect("write ok");
    fs::write(
        &bad_file,
        "/// 第一行文档\n/// 第二行文档\npub fn noisy() -> i32 { 1 }\n",
    )
    .expect("write bad");

    let diags = check_comment_density(dir.path(), "ast-grep").expect("ast-grep scan");
    assert_eq!(diags.len(), 1, "仅 bad.rs 应违规：{diags:?}");
    assert_eq!(diags[0].rule, COMMENT_DENSITY);
    assert_eq!(diags[0].location, "crates/demo/src/bad.rs");
}

#[test]
fn mojibake_replacement_char_is_rejected() {
    let diag = forge_lints::comment_density::mojibake_diagnostic(
        "crates/x/src/a.rs",
        "fn f() {} // \u{FFFD}\u{FFFD}",
    )
    .expect("U+FFFD 应报乱码");
    assert_eq!(diag.rule, forge_lints::comment_density::MOJIBAKE);
}

#[test]
fn mojibake_gbk_misdecoded_marker_is_rejected() {
    let diag = forge_lints::comment_density::mojibake_diagnostic(
        "crates/x/tests/fixture.rs",
        "// 鏍囬: 杈涘害銆傜姸鎬",
    )
    .expect("GBK 误解码特征串应报乱码");
    assert!(diag.location.ends_with("fixture.rs"));
}

#[test]
fn proper_chinese_text_passes_mojibake_check() {
    assert!(
        forge_lints::comment_density::mojibake_diagnostic(
            "crates/x/src/lib.rs",
            "//! 文档根：规格、探针、圆桌纪要。\nfn main() {}"
        )
        .is_none()
    );
}
