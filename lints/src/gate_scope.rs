use std::collections::BTreeSet;
use std::path::Path;

use crate::CargoMetadata;

const ROOT_BUILD_CONFIG_PATHS: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "deny.toml",
    "clippy.toml",
    "rust-toolchain.toml",
    ".cargo",
    "lints",
    "vendor",
    "githooks",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateScope {
    Workspace,
    Packages(Vec<String>),
}

impl GateScope {
    #[must_use]
    pub fn selector(&self) -> Vec<String> {
        match self {
            Self::Workspace => vec!["--workspace".to_owned()],
            Self::Packages(names) => names
                .iter()
                .flat_map(|name| ["-p".to_owned(), name.clone()])
                .collect(),
        }
    }

    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Workspace => "全工作区".to_owned(),
            Self::Packages(names) => format!("{}（含反向依赖）", names.join(", ")),
        }
    }
}

/// 改动落在 workspace 成员内时，返回这些成员及其全部反向依赖；命中根构建配置、或无任何成员命中则回退全工作区，成员外的其余路径不计入。
#[must_use]
pub fn resolve_scope(metadata: &CargoMetadata, changed: &[&Path]) -> GateScope {
    let members: Vec<(&str, &Path)> = metadata
        .packages
        .iter()
        .filter(|pkg| metadata.workspace_members.contains(&pkg.id))
        .filter_map(|pkg| {
            Some((
                pkg.name.as_str(),
                pkg.manifest_path
                    .parent()?
                    .strip_prefix(&metadata.workspace_root)
                    .ok()?,
            ))
        })
        .collect();

    let mut hit: BTreeSet<&str> = BTreeSet::new();
    for path in changed {
        if ROOT_BUILD_CONFIG_PATHS
            .iter()
            .any(|root| path.starts_with(root))
        {
            return GateScope::Workspace;
        }
        if let Some((name, _)) = members.iter().find(|(_, dir)| path.starts_with(dir)) {
            hit.insert(name);
        }
    }
    if hit.is_empty() {
        return GateScope::Workspace;
    }

    loop {
        let dependents: Vec<&str> = metadata
            .packages
            .iter()
            .filter(|pkg| metadata.workspace_members.contains(&pkg.id))
            .filter(|pkg| !hit.contains(pkg.name.as_str()))
            .filter(|pkg| {
                pkg.dependencies
                    .iter()
                    .any(|dep| hit.contains(dep.name.as_str()))
            })
            .map(|pkg| pkg.name.as_str())
            .collect();
        if dependents.is_empty() {
            break;
        }
        hit.extend(dependents);
    }

    GateScope::Packages(hit.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{GateScope, resolve_scope};
    use crate::{CargoMetadata, DepMeta, PackageMeta};

    fn pkg(name: &str, dir: &str, deps: &[&str]) -> PackageMeta {
        PackageMeta {
            id: name.to_owned(),
            name: name.to_owned(),
            version: "0.0.0".to_owned(),
            manifest_path: PathBuf::from("/ws").join(dir).join("Cargo.toml"),
            dependencies: deps
                .iter()
                .map(|dep| DepMeta {
                    name: (*dep).to_owned(),
                    kind: None,
                    features: Vec::new(),
                })
                .collect(),
        }
    }

    fn metadata() -> CargoMetadata {
        let packages = vec![
            pkg("forge-infra", "crates/forge-infra", &[]),
            pkg("forge-agents", "crates/forge-agents", &["forge-infra"]),
            pkg("forge-ui", "crates/forge-ui", &["forge-agents"]),
            pkg("forge-cli", "crates/forge-cli", &["forge-infra"]),
            pkg("forge-lints", "lints", &[]),
        ];
        CargoMetadata {
            workspace_root: PathBuf::from("/ws"),
            workspace_members: packages.iter().map(|p| p.id.clone()).collect(),
            packages,
        }
    }

    fn scope(paths: &[&str]) -> GateScope {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        resolve_scope(&metadata(), &refs)
    }

    fn names(scope: GateScope) -> Vec<String> {
        let GateScope::Packages(names) = scope else {
            panic!("expected package scope");
        };
        names
    }

    #[test]
    fn leaf_crate_change_stays_on_itself() {
        assert_eq!(names(scope(&["crates/forge-ui/src/lib.rs"])), ["forge-ui"]);
    }

    #[test]
    fn library_change_pulls_in_transitive_dependents() {
        assert_eq!(
            names(scope(&["crates/forge-infra/src/lib.rs"])),
            ["forge-agents", "forge-cli", "forge-infra", "forge-ui"]
        );
    }

    #[test]
    fn manifest_counts_as_its_crate() {
        assert_eq!(
            names(scope(&["crates/forge-agents/Cargo.toml"])),
            ["forge-agents", "forge-ui"]
        );
    }

    #[test]
    fn path_outside_any_crate_falls_back_to_workspace() {
        assert_eq!(
            scope(&["crates/forge-ui/src/lib.rs", "deny.toml"]),
            GateScope::Workspace
        );
    }

    #[test]
    fn crate_name_as_bare_directory_prefix_does_not_match() {
        assert_eq!(
            scope(&["crates/forge-ui-extra/src/lib.rs"]),
            GateScope::Workspace
        );
    }

    #[test]
    fn no_change_falls_back_to_workspace() {
        assert_eq!(scope(&[]), GateScope::Workspace);
    }

    #[test]
    fn non_build_paths_alone_fall_back_to_workspace() {
        assert_eq!(
            scope(&[".forge/specs/x.md", ".knowledge/y.md"]),
            GateScope::Workspace
        );
    }

    #[test]
    fn non_build_paths_do_not_pull_scope_back_to_workspace() {
        assert_eq!(
            names(scope(&[
                ".forge/specs/x.md",
                ".knowledge/y.md",
                "crates/forge-ui/src/lib.rs",
            ])),
            ["forge-ui"]
        );
    }

    #[test]
    fn root_build_config_changes_fall_back_to_workspace() {
        for root in [
            "Cargo.toml",
            "Cargo.lock",
            "deny.toml",
            "clippy.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "lints/src/x.rs",
            "vendor/x",
            "githooks/x",
        ] {
            assert_eq!(
                scope(&["crates/forge-ui/src/lib.rs", root]),
                GateScope::Workspace,
                "{root}"
            );
        }
    }

    #[test]
    fn selector_flags() {
        assert_eq!(GateScope::Workspace.selector(), ["--workspace"]);
        assert_eq!(
            GateScope::Packages(vec!["a".to_owned(), "b".to_owned()]).selector(),
            ["-p", "a", "-p", "b"]
        );
    }
}
