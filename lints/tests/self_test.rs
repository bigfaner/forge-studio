//! 验证架构边界检查的每条规则：该报的能报、不该报的不报，且诊断携带可定位的修复指引。

use std::fs;
use std::path::PathBuf;

use forge_lints::{
    BOUNDARIES, CargoMetadata, DepMeta, Diagnostic, EXTERNAL_BOUNDARIES, NORMAL_FEATURES,
    PROD_NO_TEST_DEPS, PackageMeta, WORKSPACE_LINTS, check_workspace, inherits_workspace_lints,
};
use tempfile::TempDir;

const REGISTERED: [(&str, &[&str]); 6] = [
    (
        "forge-cli",
        &["forge-mcp", "forge-spec", "forge-infra", "forge-db"],
    ),
    ("forge-mcp", &["forge-spec", "forge-infra", "forge-db"]),
    ("forge-spec", &["forge-infra", "forge-db"]),
    ("forge-infra", &[]),
    ("forge-db", &[]),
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
            packages.push(PackageMeta {
                id: format!("path+file:///{name}#0.1.0"),
                name: name.to_owned(),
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
