use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::errors::{SpecError, SpecErrorCode};

pub const SPEC_DOC_ROOT: &str = ".forge/specs";

pub const SPEC_DOC_FILE_NAME: &str = "spec.md";

pub fn spec_doc_rel_path(slug: &str) -> Result<String, SpecError> {
    if slug.is_empty() || slug.contains('/') || slug.contains('\\') || slug.contains("..") {
        return Err(SpecError::new(
            SpecErrorCode::SlugInvalid,
            format!("非法 slug：{slug:?}——须为非空路径段，不含路径分隔符与 .."),
        ));
    }
    Ok(format!("{SPEC_DOC_ROOT}/{slug}/{SPEC_DOC_FILE_NAME}"))
}

fn has_windows_drive_or_root(rel_path: &str) -> bool {
    let bytes = rel_path.as_bytes();
    rel_path.starts_with('/')
        || rel_path.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

pub fn assert_doc_rel_path(rel_path: &str) -> Result<(), SpecError> {
    let p = Path::new(rel_path);
    let has_parent_segment = rel_path.split(['/', '\\']).any(|seg| seg == "..");
    if rel_path.is_empty()
        || p.is_absolute()
        || has_windows_drive_or_root(rel_path)
        || p.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
        || has_parent_segment
    {
        return Err(SpecError::new(
            SpecErrorCode::DocPathInvalid,
            format!("非法文档路径：{rel_path:?}——须为相对路径，不含盘符、根锚与 .. 段"),
        ));
    }
    Ok(())
}

/// 两段式发布缝：事务前 `stage` 写临时文件、提交后 `publish` 改名，写事务内零文件 IO。
pub trait DocWriter {
    fn stage(&self, rel_path: &str, content: &str) -> Result<(), SpecError>;

    fn publish(&self, rel_path: &str) -> Result<(), SpecError>;

    fn discard(&self, rel_path: &str) -> Result<(), SpecError>;

    fn remove(&self, rel_path: &str) -> Result<(), SpecError>;
}

#[derive(Debug)]
pub struct FsDocWriter {
    pub project_root: PathBuf,
}

impl DocWriter for FsDocWriter {
    fn stage(&self, rel_path: &str, content: &str) -> Result<(), SpecError> {
        self.with_abs(rel_path, |abs| {
            let tmp = tmp_of(abs);
            let fail = |e: std::io::Error| {
                SpecError::new(
                    SpecErrorCode::DocWrite,
                    format!("Spec 文档暂存失败：rel_path={rel_path} {e}"),
                )
            };
            if let Some(dir) = abs.parent() {
                fs::create_dir_all(dir).map_err(fail)?;
            }
            fs::write(&tmp, content).map_err(fail)
        })
    }

    fn publish(&self, rel_path: &str) -> Result<(), SpecError> {
        self.with_abs(rel_path, |abs| {
            let tmp = tmp_of(abs);
            fs::rename(&tmp, abs).map_err(|e| {
                SpecError::new(
                    SpecErrorCode::DocWrite,
                    format!("Spec 文档发布失败：rel_path={rel_path} {e}"),
                )
            })
        })
    }

    fn discard(&self, rel_path: &str) -> Result<(), SpecError> {
        self.with_abs(rel_path, |abs| {
            let tmp = tmp_of(abs);
            match fs::remove_file(&tmp) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(SpecError::new(
                    SpecErrorCode::DocWrite,
                    format!("Spec 文档暂存清理失败：rel_path={rel_path} {e}"),
                )),
            }
        })
    }

    fn remove(&self, rel_path: &str) -> Result<(), SpecError> {
        self.with_abs(rel_path, |abs| match fs::remove_file(abs) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SpecError::new(
                SpecErrorCode::DocWrite,
                format!("Spec 文档移除失败：rel_path={rel_path} {e}"),
            )),
        })
    }
}

#[must_use]
pub fn join_doc_rel_path(project_root: &Path, rel_path: &str) -> PathBuf {
    project_root.join(rel_path.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR))
}

impl FsDocWriter {
    fn with_abs<T>(
        &self,
        rel_path: &str,
        f: impl FnOnce(&Path) -> Result<T, SpecError>,
    ) -> Result<T, SpecError> {
        f(&join_doc_rel_path(&self.project_root, rel_path))
    }
}

fn tmp_of(abs: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", abs.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_doc_rel_path_splits_both_slashes_into_segments() {
        let joined = join_doc_rel_path(Path::new("/repo"), r"docs\sub/spec.md");
        assert_eq!(
            joined,
            Path::new("/repo").join("docs").join("sub").join("spec.md")
        );
    }
}
