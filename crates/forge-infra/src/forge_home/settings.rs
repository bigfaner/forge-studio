use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "studio-settings.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioSettings {
    #[serde(default)]
    pub forge_cli_path: Option<PathBuf>,
}

#[must_use]
pub fn load(forge_home: &Path) -> (StudioSettings, Option<String>) {
    let file = forge_home.join(FILE_NAME);
    match fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str::<StudioSettings>(&text) {
            Ok(settings) => (settings, None),
            Err(e) => (
                StudioSettings::default(),
                Some(format!("{FILE_NAME} 非法，视为默认：{e}")),
            ),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (StudioSettings::default(), None),
        Err(e) => (
            StudioSettings::default(),
            Some(format!("{FILE_NAME} 不可读，视为默认：{e}")),
        ),
    }
}

pub fn store(forge_home: &Path, settings: &StudioSettings) -> io::Result<()> {
    let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
    write_atomic(&forge_home.join(FILE_NAME), text.as_bytes())
}

pub(super) fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let existing_perms = fs::metadata(path).ok().map(|meta| meta.permissions());
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = fs::write(&tmp, content)
        .and_then(|()| {
            if let Some(perms) = existing_perms {
                fs::set_permissions(&tmp, perms)?;
            }
            Ok(())
        })
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
