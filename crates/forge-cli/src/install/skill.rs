//! 技能文件：多文件原子写入与逐级空目录卸载。落点由宿主落点表给出。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) const MANAGED_REL_PATHS: &[&str] = &["SKILL.md", "agents/openai.yaml"];

pub(crate) fn install_dir(
    skill_dir: &Path,
    skill_name: &str,
    files: &BTreeMap<PathBuf, String>,
) -> io::Result<()> {
    let target_dir = skill_dir.join(skill_name);
    for (rel, content) in files {
        super::write_atomic(&target_dir.join(rel), content)?;
    }
    Ok(())
}

pub(crate) fn uninstall_dir(
    skill_dir: &Path,
    skill_name: &str,
    managed_rel_paths: &[&str],
) -> io::Result<()> {
    let target_dir = skill_dir.join(skill_name);
    let mut dirs_to_prune = BTreeSet::new();
    for rel in managed_rel_paths {
        let file = target_dir.join(rel);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
        let mut cur = file.parent();
        while let Some(dir) = cur {
            dirs_to_prune.insert(dir.to_path_buf());
            if dir == skill_dir {
                break;
            }
            cur = dir.parent();
        }
    }
    for dir in dirs_to_prune.into_iter().rev() {
        super::prune_dir_if_empty(&dir);
    }
    Ok(())
}
