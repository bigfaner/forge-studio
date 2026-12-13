//! grilling 技能文件：写入与移除，重复安装覆盖。落点由宿主落点表给出。

use std::fs;
use std::io;
use std::path::Path;

pub(crate) fn install(file: &Path, content: &str) -> io::Result<()> {
    super::write_atomic(file, content)
}

pub(crate) fn uninstall(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    if let Some(dir) = file.parent() {
        super::prune_dir_if_empty(dir);
        if let Some(parent) = dir.parent() {
            super::prune_dir_if_empty(parent);
        }
    }
    Ok(())
}
