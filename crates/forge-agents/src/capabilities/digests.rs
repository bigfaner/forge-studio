use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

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
