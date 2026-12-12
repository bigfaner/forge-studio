//! grilling 技能文件：写入与移除，重复安装覆盖。

use std::fs;
use std::io;
use std::path::Path;

const GRILLING: &str = include_str!("../../assets/grilling.md");

pub(crate) fn install(root: &Path) -> io::Result<()> {
    let file = root
        .join(".claude")
        .join("skills")
        .join("grilling")
        .join("SKILL.md");
    super::write_atomic(&file, GRILLING)
}

pub(crate) fn uninstall(root: &Path) -> io::Result<()> {
    let dir = root.join(".claude").join("skills").join("grilling");
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
