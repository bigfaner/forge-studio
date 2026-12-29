use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::non_empty_env;
use crate::ports::EnvProbe;

pub const MARKER: &str = "# forge-studio";

#[derive(Debug, Error)]
pub enum ZshrcError {
    #[error("$HOME 未设置，无法定位 ~/.zshrc")]
    HomeMissing,
    #[error("~/.zshrc 不存在，拒绝创建")]
    Missing,
    #[error("~/.zshrc 只读，拒绝改写")]
    ReadOnly,
    #[error("~/.zshrc 是符号链接（dotfiles 托管），拒绝改写")]
    Symlinked,
    #[error("~/.zshrc 读写失败：{0}")]
    Io(#[source] io::Error),
}

/// `cli_dir` 是生效 Forge CLI 所在目录（不是 forge 根）：手抄行与标记行都指向它。
#[must_use]
pub fn path_line(cli_dir: &Path) -> String {
    format!("export PATH=\"{}:$PATH\" {MARKER}", cli_dir.display())
}

pub fn is_enabled(probe: &impl EnvProbe) -> Result<bool, ZshrcError> {
    Ok(zshrc(probe)?.has_marker())
}

/// 写入指向 `cli_dir` 的标记行；已有指向其它目录的标记行一并替换。
pub fn enable(probe: &impl EnvProbe, cli_dir: &Path) -> Result<(), ZshrcError> {
    let file = zshrc(probe)?;
    let content = file.writable_content()?;
    let line = path_line(cli_dir);
    let marker_lines: Vec<&str> = content.lines().filter(|l| l.contains(MARKER)).collect();
    if marker_lines.len() == 1 && marker_lines[0].trim() == line {
        return Ok(());
    }
    let mut next = String::with_capacity(content.len());
    for existing in content.split_inclusive('\n') {
        if !existing.contains(MARKER) {
            next.push_str(existing);
        }
    }
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(&line);
    next.push('\n');
    file.overwrite(&next)
}

pub fn disable(probe: &impl EnvProbe) -> Result<(), ZshrcError> {
    let file = zshrc(probe)?;
    let content = file.writable_content()?;
    let mut remaining = String::with_capacity(content.len());
    let mut removed = false;
    for line in content.split_inclusive('\n') {
        if line.contains(MARKER) {
            removed = true;
        } else {
            remaining.push_str(line);
        }
    }
    if removed {
        file.overwrite(&remaining)
    } else {
        Ok(())
    }
}

struct Zshrc {
    path: PathBuf,
    content: Option<String>,
    readonly: bool,
}

impl Zshrc {
    fn has_marker(&self) -> bool {
        self.content
            .as_ref()
            .is_some_and(|content| content.contains(MARKER))
    }

    fn writable_content(&self) -> Result<&str, ZshrcError> {
        let content = self.content.as_deref().ok_or(ZshrcError::Missing)?;
        if self.readonly {
            return Err(ZshrcError::ReadOnly);
        }
        Ok(content)
    }

    fn overwrite(&self, content: &str) -> Result<(), ZshrcError> {
        super::settings::write_atomic(&self.path, content.as_bytes()).map_err(ZshrcError::Io)
    }
}

fn zshrc(probe: &impl EnvProbe) -> Result<Zshrc, ZshrcError> {
    let home = non_empty_env(probe, "HOME").ok_or(ZshrcError::HomeMissing)?;
    let path = Path::new(&home).join(".zshrc");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Zshrc {
                path,
                content: None,
                readonly: false,
            });
        }
        Err(e) => return Err(ZshrcError::Io(e)),
    };
    if metadata.file_type().is_symlink() {
        return Err(ZshrcError::Symlinked);
    }
    let content = fs::read_to_string(&path).map_err(ZshrcError::Io)?;
    Ok(Zshrc {
        path,
        content: Some(content),
        readonly: metadata.permissions().readonly(),
    })
}
