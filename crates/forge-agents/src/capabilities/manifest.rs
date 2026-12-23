use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::CapabilityError;
use crate::install::write_atomic;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    #[serde(default)]
    pub disabled_skills: Vec<String>,
    #[serde(default)]
    pub disabled_experts: Vec<String>,
    #[serde(default)]
    pub sources: BTreeMap<String, String>,
}

pub(crate) fn load(cap_root: &Path) -> (ManifestFile, Vec<String>) {
    let file = cap_root.join("manifest.json");
    match fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<ManifestFile>(&text) {
            Ok(manifest) => (manifest, Vec::new()),
            Err(e) => (
                ManifestFile::default(),
                vec![format!("manifest.json 非法，视为空名单：{e}")],
            ),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (ManifestFile::default(), Vec::new()),
        Err(e) => (
            ManifestFile::default(),
            vec![format!("manifest.json 不可读，视为空名单：{e}")],
        ),
    }
}

pub(crate) fn store(cap_root: &Path, manifest: &ManifestFile) -> Result<(), CapabilityError> {
    let text = serde_json::to_string_pretty(manifest).map_err(io::Error::other)?;
    write_atomic(&cap_root.join("manifest.json"), &text)?;
    Ok(())
}
