//! 规格文档落盘：slug → 相对路径派生纯函数与临时文件 + rename 原子写缝。

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::errors::{SpecError, SpecErrorCode};

/// Spec 文档树根（相对项目检出根）。
pub const SPEC_DOC_ROOT: &str = ".forge/specs";

/// Spec 文档固定文件名。
pub const SPEC_DOC_FILE_NAME: &str = "spec.md";

/// Spec 文档相对路径派生单源：`.forge/specs/{slug}/spec.md`。
/// slug 须非空且不含 `/`、`\` 与 `..`（路径段安全性守卫——越界即拒绝，零静默纠正）。
///
/// # Errors
/// slug 为空、含路径分隔符或 `..` 时返回 [`SpecErrorCode::SlugInvalid`]。
pub fn spec_doc_rel_path(slug: &str) -> Result<String, SpecError> {
    if slug.is_empty() || slug.contains('/') || slug.contains('\\') || slug.contains("..") {
        return Err(SpecError::new(
            SpecErrorCode::SlugInvalid,
            format!("非法 slug：{slug:?}——须为非空路径段，不含路径分隔符与 .."),
        ));
    }
    Ok(format!("{SPEC_DOC_ROOT}/{slug}/{SPEC_DOC_FILE_NAME}"))
}

/// 文档相对路径形状守卫单源：须为相对路径，不含 `..` 段、盘符与根锚
/// （越界即拒绝，零静默纠正——`..` 段按 `/` 与 `\` 两种分隔符口径拦截）。
///
/// # Errors
/// 空串、绝对路径、含盘符 / 根锚或 `..` 段时返回 [`SpecErrorCode::DocPathInvalid`]。
pub fn assert_doc_rel_path(rel_path: &str) -> Result<(), SpecError> {
    let p = Path::new(rel_path);
    let has_parent_segment = rel_path.split(['/', '\\']).any(|seg| seg == "..");
    if rel_path.is_empty()
        || p.is_absolute()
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

/// 文档写缝：两段式发布——事务前 [`DocWriter::stage`] 写临时文件、事务提交后
/// [`DocWriter::publish`] 改名落正式文件，失败路径 [`DocWriter::discard`] 清理
/// 临时文件。写事务闭包内零文件 IO。装配面注 [`FsDocWriter`]，测试注桩。
pub trait DocWriter {
    /// 事务前暂存：内容写入正式文件同目录的临时文件（`{正式名}.tmp`）。
    ///
    /// # Errors
    /// 任一步失败上抛，调用方清理暂存并拒绝。
    fn stage(&self, rel_path: &str, content: &str) -> Result<(), SpecError>;

    /// 事务提交成功后发布：临时文件改名为正式文件。
    ///
    /// # Errors
    /// 任一步失败上抛，调用方清理暂存。
    fn publish(&self, rel_path: &str) -> Result<(), SpecError>;

    /// 失败清理：删除暂存临时文件；文件不存在视为成功（幂等）。
    ///
    /// # Errors
    /// 移除失败上抛。
    fn discard(&self, rel_path: &str) -> Result<(), SpecError>;

    /// 移除一份正式文档（幂等）。
    ///
    /// # Errors
    /// 移除失败上抛；文件不存在视为成功（幂等）。
    fn remove(&self, rel_path: &str) -> Result<(), SpecError>;
}

/// 文档写缝真实现：相对路径锚定项目检出根，临时文件 + rename 原子发布。
#[derive(Debug)]
pub struct FsDocWriter {
    /// 项目检出根锚。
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

impl FsDocWriter {
    fn with_abs<T>(
        &self,
        rel_path: &str,
        f: impl FnOnce(&Path) -> Result<T, SpecError>,
    ) -> Result<T, SpecError> {
        f(&self.project_root.join(rel_path))
    }
}

fn tmp_of(abs: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", abs.display()))
}
