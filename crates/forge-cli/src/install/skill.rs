//! grilling 技能文件：写入与移除，重复安装覆盖。落点由宿主落点表给出。

use std::fs;
use std::io;
use std::path::Path;

pub(crate) fn install(file: &Path, content: &str) -> io::Result<()> {
    super::write_atomic(file, content)
}

pub(crate) fn uninstall(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
