use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::cli_locate::forge_cli_path;

const DIGEST_CHUNK: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementState {
    Placed,
    UpToDate,
    Refreshed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub state: PlacementState,
    pub path: PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[error("{}：{}（{source}）", code.as_str(), path.display())]
pub struct PlaceError {
    pub code: PlaceErrorCode,
    pub path: PathBuf,
    #[source]
    pub source: io::Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceErrorCode {
    RootNotWritable,
    SourceRead,
    Digest,
    Replace,
}

impl PlaceErrorCode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RootNotWritable => "root-not-writable",
            Self::SourceRead => "source-read",
            Self::Digest => "digest",
            Self::Replace => "replace",
        }
    }
}

#[must_use]
pub fn ast_grep_path(forge_home: &Path) -> PathBuf {
    forge_home
        .join("bin")
        .join(format!("ast-grep{}", std::env::consts::EXE_SUFFIX))
}

#[must_use]
pub fn ast_grep_bundled_source(studio_exe: &Path) -> PathBuf {
    let sibling = studio_exe
        .parent()
        .unwrap_or(studio_exe)
        .join(format!("ast-grep{}", std::env::consts::EXE_SUFFIX));
    #[cfg(target_os = "linux")]
    if !sibling.exists() {
        return PathBuf::from("/usr/lib/forge-studio/ast-grep");
    }
    sibling
}

pub fn place_forge_cli(source: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError> {
    place_binary(source, &forge_cli_path(forge_home), forge_home)
}

pub fn place_ast_grep(source: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError> {
    place_binary(source, &ast_grep_path(forge_home), forge_home)
}

fn place_binary(
    source: &Path,
    target: &Path,
    forge_home: &Path,
) -> Result<Option<Placement>, PlaceError> {
    if !source.exists() {
        return Ok(None);
    }
    let bin_dir = target.parent().unwrap_or(forge_home);
    fs::create_dir_all(bin_dir).map_err(|err| PlaceError {
        code: PlaceErrorCode::RootNotWritable,
        path: bin_dir.to_path_buf(),
        source: err,
    })?;
    let source_digest = digest_of(source).map_err(|err| PlaceError {
        code: PlaceErrorCode::SourceRead,
        path: source.to_path_buf(),
        source: err,
    })?;
    if !target.exists() {
        replace_with(source, target)?;
        return Ok(Some(Placement {
            state: PlacementState::Placed,
            path: target.to_path_buf(),
        }));
    }
    let target_digest = digest_of(target).map_err(|err| PlaceError {
        code: PlaceErrorCode::Digest,
        path: target.to_path_buf(),
        source: err,
    })?;
    if source_digest == target_digest {
        return Ok(Some(Placement {
            state: PlacementState::UpToDate,
            path: target.to_path_buf(),
        }));
    }
    replace_with(source, target)?;
    Ok(Some(Placement {
        state: PlacementState::Refreshed,
        path: target.to_path_buf(),
    }))
}

fn digest_of(path: &Path) -> Result<[u8; 32], io::Error> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; DIGEST_CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buffer[..read]);
    }
}

fn replace_with(source: &Path, target: &Path) -> Result<(), PlaceError> {
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("bin");
    let tmp = target.with_file_name(format!(".{file_name}-{}.tmp", std::process::id()));
    if let Err(err) = fs::copy(source, &tmp).and_then(|_| fs::rename(&tmp, target)) {
        let _ = fs::remove_file(&tmp);
        return Err(PlaceError {
            code: PlaceErrorCode::Replace,
            path: target.to_path_buf(),
            source: err,
        });
    }
    Ok(())
}
