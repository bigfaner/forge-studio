pub mod digests;
pub mod manifest;
mod naming;
mod tree;

pub use tree::tree_digest;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forge_infra::forge_dirs::{DirError, DirParams, DirSources, registry, resolve};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CapabilityError {
    #[error("能力名不合法：只能用小写字母、数字与连字符")]
    InvalidName,
    #[error("能力名与既有条目重名")]
    DuplicateName,
    #[error("能力树内相对路径越界")]
    InvalidRelPath,
    #[error("目录解析失败")]
    Dir(#[from] DirError),
}

impl CapabilityError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            CapabilityError::InvalidName => "ERR_CAPABILITY_NAME_INVALID",
            CapabilityError::DuplicateName => "ERR_CAPABILITY_NAME_DUPLICATE",
            CapabilityError::InvalidRelPath => "ERR_CAPABILITY_REL_PATH_INVALID",
            CapabilityError::Dir(err) => err.code(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityKind {
    Skill,
    Expert,
}

#[derive(Debug, Clone)]
pub struct CustomEntry {
    pub kind: CapabilityKind,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub canonical: Option<String>,
    pub agents: BTreeMap<String, Option<String>>,
}

#[cfg_attr(not(test), expect(dead_code, reason = "1.2 接入公开读写 API"))]
fn capabilities_root(forge_home: &Path) -> Result<PathBuf, CapabilityError> {
    let sources = DirSources {
        forge_home: forge_home.to_path_buf(),
        workspace_root: PathBuf::new(),
        project_root: PathBuf::new(),
    };
    let resolved = resolve(&registry(), &sources, &DirParams::default())?;
    resolved
        .get("capabilities.home")
        .and_then(|dir| dir.dir.clone())
        .ok_or(CapabilityError::Dir(DirError::UnknownKey {
            key: "capabilities.home".to_owned(),
            valid: Vec::new(),
        }))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn capabilities_root_is_forge_home_capabilities() {
        let home = tempdir().expect("临时目录应可创建");
        let root = capabilities_root(home.path()).expect("解析应成功");
        assert_eq!(root, home.path().join("capabilities"));
    }
}
