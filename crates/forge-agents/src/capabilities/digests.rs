use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::CapabilityError;
use crate::install::write_atomic;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestsFile {
    #[serde(default)]
    pub skills: BTreeMap<String, EntryDigests>,
    #[serde(default)]
    pub experts: BTreeMap<String, EntryDigests>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDigests {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    #[serde(default)]
    pub agents: BTreeMap<String, Option<String>>,
}

pub(crate) fn load(cap_root: &Path) -> (DigestsFile, Vec<String>) {
    let file = cap_root.join("digests.json");
    match fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<DigestsFile>(&text) {
            Ok(digests) => (digests, Vec::new()),
            Err(e) => (
                DigestsFile::default(),
                vec![format!("digests.json 非法，视为空摘要表：{e}")],
            ),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (DigestsFile::default(), Vec::new()),
        Err(e) => (
            DigestsFile::default(),
            vec![format!("digests.json 不可读，视为空摘要表：{e}")],
        ),
    }
}

pub(crate) fn store(cap_root: &Path, digests: &DigestsFile) -> Result<(), CapabilityError> {
    let text = serde_json::to_string_pretty(digests).map_err(io::Error::other)?;
    write_atomic(&cap_root.join("digests.json"), &text)?;
    Ok(())
}

pub(crate) fn file_digest(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}
