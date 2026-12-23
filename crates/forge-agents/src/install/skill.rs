//! 技能文件：多文件原子写入与逐级空目录卸载。落点由 agent 应用落点表给出。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::Agent;

pub(crate) const MANAGED_REL_PATHS: &[&str] = &["SKILL.md", "agents/openai.yaml"];

pub(crate) struct BackupBatch {
    backup_root: PathBuf,
    timestamp: String,
    batch_dir: Option<PathBuf>,
}

impl BackupBatch {
    pub(crate) fn new(backup_base: &Path, agent: Agent, now_utc: DateTime<Utc>) -> Self {
        Self {
            backup_root: backup_base.join(agent.definition().identity.cli_name),
            timestamp: now_utc.format("%Y-%m-%dT%H-%M-%SZ").to_string(),
            batch_dir: None,
        }
    }

    pub(crate) fn created_dir(&self) -> Option<&Path> {
        self.batch_dir.as_deref()
    }

    fn ensure_dir(&mut self) -> io::Result<&Path> {
        if self.batch_dir.is_none() {
            fs::create_dir_all(&self.backup_root)?;
            let dir = allocate_batch_dir(&self.backup_root, &self.timestamp)?;
            self.batch_dir = Some(dir);
        }
        self.batch_dir
            .as_deref()
            .ok_or_else(|| io::Error::other("备份目录状态异常"))
    }
}

pub(crate) fn install_dir(
    skill_dir: &Path,
    skill_name: &str,
    files: &BTreeMap<PathBuf, String>,
    backup: Option<&mut BackupBatch>,
) -> io::Result<()> {
    let target_dir = skill_dir.join(skill_name);
    match fs::symlink_metadata(&target_dir) {
        Ok(meta) => {
            // Root cause: 冲突清场的判据是「目录含本应用托管路径残留」（上次安装/跨宿主指纹）。
            // 无托管残留的目录是用户领地——只增量写入托管文件，不整树备份清场，
            // 否则用户自建文件会被随目录搬进备份。
            if managed_residue_present(&target_dir) {
                if let Some(batch) = backup {
                    if !trees_match(&target_dir, files) {
                        let batch_dir = batch.ensure_dir()?;
                        let backup_skill_dir = batch_dir.join("skills").join(skill_name);
                        copy_tree(&target_dir, &backup_skill_dir)?;
                        remove_target(&target_dir, meta.file_type().is_dir())?;
                    }
                } else {
                    clean_stale_managed_files(&target_dir, files)?;
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    write_managed_files(&target_dir, files)?;
    Ok(())
}

fn write_managed_files(target_dir: &Path, files: &BTreeMap<PathBuf, String>) -> io::Result<()> {
    for (rel, content) in files {
        super::write_atomic(&target_dir.join(rel), content)?;
    }
    Ok(())
}

fn managed_residue_present(target_dir: &Path) -> bool {
    MANAGED_REL_PATHS
        .iter()
        .any(|rel| fs::symlink_metadata(target_dir.join(rel)).is_ok())
}

fn allocate_batch_dir(backup_root: &Path, timestamp: &str) -> io::Result<PathBuf> {
    let base = backup_root.join(timestamp);
    match fs::create_dir(&base) {
        Ok(()) => return Ok(base),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    for suffix in 1_u64.. {
        let candidate = backup_root.join(format!("{timestamp}-{suffix}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "无法分配唯一备份目录",
    ))
}

pub(crate) fn install_tree_dir(
    skill_dir: &Path,
    name: &str,
    files: &BTreeMap<PathBuf, Vec<u8>>,
    backup: Option<&mut BackupBatch>,
    recover_from_backup: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let target_dir = skill_dir.join(name);
    match fs::symlink_metadata(&target_dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return Err(reject_entry(
                    name,
                    &format!("落点不是目录：{}", target_dir.display()),
                ));
            }
            check_regular_tree(&target_dir, name)?;
            if trees_match(&target_dir, files) {
                return Ok(());
            }
            if let Some(batch) = backup {
                let batch_dir = batch.ensure_dir()?;
                copy_tree(&target_dir, &batch_dir.join("skills").join(name))?;
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    write_tree_atomically_with_recovery(&target_dir, files, &RealFs, recover_from_backup)
}

pub(crate) fn uninstall_tree_dir(skill_dir: &Path, name: &str) -> io::Result<()> {
    let target_dir = skill_dir.join(name);
    match fs::symlink_metadata(&target_dir) {
        Ok(_) => fs::remove_dir_all(&target_dir)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    super::prune_dir_if_empty(skill_dir);
    Ok(())
}

fn reject_entry(name: &str, detail: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("技能 {name}：{detail}"))
}

fn check_regular_tree(dir: &Path, name: &str) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_symlink() {
            return Err(reject_entry(
                name,
                &format!("落点含符号链接：{}", path.display()),
            ));
        }
        if file_type.is_dir() {
            check_regular_tree(&path, name)?;
        } else if !file_type.is_file() {
            return Err(reject_entry(
                name,
                &format!("落点含非常规文件：{}", path.display()),
            ));
        }
    }
    Ok(())
}

pub(crate) trait SwapFs {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;
}

struct RealFs;

impl SwapFs for RealFs {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }
}

pub(crate) fn write_tree_atomically(
    target: &Path,
    files: &BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<()> {
    write_tree_atomically_with_recovery(target, files, &RealFs, |_| Ok(()))
}

pub(crate) fn write_tree_atomically_with_recovery(
    target: &Path,
    files: &BTreeMap<PathBuf, Vec<u8>>,
    fs_ops: &impl SwapFs,
    recover_from_backup: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("目标目录缺少父目录"))?;
    let target_name = target
        .file_name()
        .ok_or_else(|| io::Error::other("目标目录缺少名称"))?
        .to_string_lossy()
        .into_owned();
    let staging = parent.join(format!(".tmp-{target_name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    if let Err(e) = stage_tree(&staging, files) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    let swapped = swap_in(
        parent,
        target,
        &target_name,
        &staging,
        fs_ops,
        recover_from_backup,
    );
    if swapped.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    swapped
}

fn swap_in(
    parent: &Path,
    target: &Path,
    target_name: &str,
    staging: &Path,
    fs_ops: &impl SwapFs,
    recover_from_backup: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let backup = if fs::symlink_metadata(target).is_ok() {
        let backup = allocate_sibling_backup(parent, target_name)?;
        fs_ops.rename(target, &backup)?;
        Some(backup)
    } else {
        None
    };
    let Some(backup) = backup else {
        return fs_ops.rename(staging, target);
    };
    if let Err(e) = fs_ops.rename(staging, target) {
        return Err(restore_backup(target, &backup, fs_ops, &e));
    }
    if let Err(e) = recover_from_backup(&backup) {
        return Err(restore_backup(target, &backup, fs_ops, &e));
    }
    if let Err(e) = fs_ops.remove_dir_all(&backup) {
        warn_backup_cleanup(&backup, &e);
    }
    Ok(())
}

fn restore_backup(
    target: &Path,
    backup: &Path,
    fs_ops: &impl SwapFs,
    cause: &io::Error,
) -> io::Error {
    if fs::symlink_metadata(target).is_ok()
        && let Err(e) = fs_ops.remove_dir_all(target)
    {
        return io::Error::new(
            cause.kind(),
            format!(
                "换入失败且旧目录恢复失败，备份保留于 {}（清场错误：{e}；起因：{cause}）",
                backup.display()
            ),
        );
    }
    match fs_ops.rename(backup, target) {
        Ok(()) => io::Error::new(
            cause.kind(),
            format!("换入失败，旧目录已恢复（{}）：{cause}", target.display()),
        ),
        Err(rb) => io::Error::new(
            cause.kind(),
            format!(
                "换入失败且旧目录恢复失败，备份保留于 {}（恢复错误：{rb}；换入错误：{cause}）",
                backup.display()
            ),
        ),
    }
}

#[expect(
    clippy::print_stderr,
    reason = "备份清理失败时须向用户保留备份位置，不静默吞错"
)]
fn warn_backup_cleanup(backup: &Path, cause: &io::Error) {
    eprintln!(
        "[forge-studio] 备份清理失败，已保留备份目录：{}（{cause}）",
        backup.display()
    );
}

fn allocate_sibling_backup(parent: &Path, target_name: &str) -> io::Result<PathBuf> {
    let base = parent.join(format!(".bak-{target_name}"));
    if fs::symlink_metadata(&base).is_err() {
        return Ok(base);
    }
    for suffix in 1_u64.. {
        let candidate = parent.join(format!(".bak-{target_name}-{suffix}"));
        if fs::symlink_metadata(&candidate).is_err() {
            return Ok(candidate);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "无法分配唯一备份目录",
    ))
}

fn stage_tree(dir: &Path, files: &BTreeMap<PathBuf, Vec<u8>>) -> io::Result<()> {
    for (rel, bytes) in files {
        let file = dir.join(rel);
        let parent = file
            .parent()
            .ok_or_else(|| io::Error::other("树内路径缺少父目录"))?;
        fs::create_dir_all(parent)?;
        fs::write(&file, bytes)?;
    }
    Ok(())
}

fn trees_match<B: AsRef<[u8]>>(target_dir: &Path, desired: &BTreeMap<PathBuf, B>) -> bool {
    let Ok(meta) = fs::symlink_metadata(target_dir) else {
        return false;
    };
    if !meta.file_type().is_dir() {
        return false;
    }
    let expected_dirs = collect_expected_dirs(desired);
    let mut actual_dirs = BTreeSet::new();
    let mut actual_files = BTreeMap::new();
    if collect_tree(
        target_dir,
        Path::new(""),
        &mut actual_dirs,
        &mut actual_files,
    )
    .is_err()
    {
        return false;
    }
    if actual_dirs != expected_dirs || actual_files.len() != desired.len() {
        return false;
    }
    desired.iter().all(|(rel, content)| {
        actual_files
            .get(rel)
            .is_some_and(|bytes| bytes.as_slice() == content.as_ref())
    })
}

fn collect_expected_dirs<B>(desired: &BTreeMap<PathBuf, B>) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::new();
    for rel in desired.keys() {
        let mut cur = rel.parent();
        while let Some(dir) = cur {
            if dir.as_os_str().is_empty() {
                break;
            }
            dirs.insert(dir.to_path_buf());
            cur = dir.parent();
        }
    }
    dirs
}

fn collect_tree(
    dir: &Path,
    rel_prefix: &Path,
    dirs: &mut BTreeSet<PathBuf>,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let rel = if rel_prefix.as_os_str().is_empty() {
            PathBuf::from(entry.file_name())
        } else {
            rel_prefix.join(entry.file_name())
        };
        if file_type.is_symlink() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "检测到符号链接"));
        }
        if file_type.is_dir() {
            dirs.insert(rel.clone());
            collect_tree(&entry.path(), &rel, dirs, files)?;
        } else if file_type.is_file() {
            files.insert(rel, fs::read(entry.path())?);
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "检测到非常规文件",
            ));
        }
    }
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("不支持备份符号链接：{}", src_path.display()),
            ));
        }
        if file_type.is_dir() {
            copy_tree(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("不支持备份非常规文件：{}", src_path.display()),
            ));
        }
    }
    Ok(())
}

fn clean_stale_managed_files(
    target_dir: &Path,
    desired: &BTreeMap<PathBuf, String>,
) -> io::Result<()> {
    let mut dirs_to_prune = BTreeSet::new();
    for rel in MANAGED_REL_PATHS {
        let rel_path = Path::new(rel);
        if desired.contains_key(rel_path) {
            continue;
        }
        let file = target_dir.join(rel_path);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
        let mut cur = file.parent();
        while let Some(dir) = cur {
            if dir == target_dir {
                break;
            }
            dirs_to_prune.insert(dir.to_path_buf());
            cur = dir.parent();
        }
    }
    for dir in dirs_to_prune.into_iter().rev() {
        super::prune_dir_if_empty(&dir);
    }
    Ok(())
}

fn remove_target(path: &Path, is_dir: bool) -> io::Result<()> {
    if is_dir {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::tempdir;

    fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
        match result {
            Ok(v) => v,
            Err(e) => unreachable!("测试前置失败：{e:?}"),
        }
    }

    #[test]
    fn backup_batch_formats_utc_without_colons_and_increments_on_collision() {
        let project = must(tempdir());
        let now = must(
            Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
                .single()
                .ok_or("invalid time"),
        );

        let mut b1 = BackupBatch::new(
            &project.path().join(".forge").join("backup"),
            Agent::Codex,
            now,
        );
        assert!(b1.created_dir().is_none());
        let d1 = must(b1.ensure_dir()).to_path_buf();
        assert_eq!(
            d1,
            project
                .path()
                .join(".forge")
                .join("backup")
                .join("codex")
                .join("2026-12-15T10-30-45Z")
        );
        let dir_name = must(d1.file_name().ok_or("missing file_name")).to_string_lossy();
        assert!(!dir_name.contains(':'));

        let mut b2 = BackupBatch::new(
            &project.path().join(".forge").join("backup"),
            Agent::Codex,
            now,
        );
        let d2 = must(b2.ensure_dir()).to_path_buf();
        assert_eq!(
            d2,
            project
                .path()
                .join(".forge")
                .join("backup")
                .join("codex")
                .join("2026-12-15T10-30-45Z-1")
        );

        let mut b3 = BackupBatch::new(
            &project.path().join(".forge").join("backup"),
            Agent::Codex,
            now,
        );
        let d3 = must(b3.ensure_dir()).to_path_buf();
        assert_eq!(
            d3,
            project
                .path()
                .join(".forge")
                .join("backup")
                .join("codex")
                .join("2026-12-15T10-30-45Z-2")
        );
    }

    #[test]
    fn trees_match_detects_extra_empty_subdir_as_diff() {
        let root = must(tempdir());
        let skill_dir = root.path().join("skills");
        let target = skill_dir.join("grilling");
        must(fs::create_dir_all(target.join("extra")));
        must(fs::write(target.join("SKILL.md"), "hello"));

        let mut desired = BTreeMap::new();
        desired.insert(PathBuf::from("SKILL.md"), "hello".to_string());

        let now = must(
            Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
                .single()
                .ok_or("invalid time"),
        );
        let mut batch = BackupBatch::new(
            &root.path().join(".forge").join("backup"),
            Agent::Antigravity,
            now,
        );
        must(install_dir(
            &skill_dir,
            "grilling",
            &desired,
            Some(&mut batch),
        ));

        assert_eq!(
            batch.created_dir(),
            Some(
                root.path()
                    .join(".forge")
                    .join("backup")
                    .join("agy")
                    .join("2026-12-15T10-30-45Z")
                    .as_path()
            )
        );
        assert!(!target.join("extra").exists());
    }

    struct FailSwapInFs;

    impl SwapFs for FailSwapInFs {
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            let from_staging = from
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".tmp-"));
            if from_staging {
                return Err(io::Error::other("注入的换入失败"));
            }
            fs::rename(from, to)
        }

        fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
            fs::remove_dir_all(path)
        }
    }

    fn old_tree() -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("SKILL.md"), b"old body\n".to_vec());
        files.insert(PathBuf::from("refs/old/a.md"), b"old note\n".to_vec());
        files
    }

    fn seed_old_tree(target: &Path, files: &BTreeMap<PathBuf, Vec<u8>>) {
        must(stage_tree(target, files));
    }

    fn sibling_names(target: &Path) -> Vec<String> {
        let parent = must(target.parent().ok_or("missing parent"));
        let prefix = format!(
            ".bak-{}",
            must(target.file_name().ok_or("missing name")).to_string_lossy()
        );
        let mut names = Vec::new();
        for entry in must(fs::read_dir(parent)) {
            let entry = must(entry);
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) || name.starts_with(".tmp-") {
                names.push(name);
            }
        }
        names
    }

    #[test]
    fn swap_in_failure_restores_old_tree_at_user_scope_layout() {
        let root = must(tempdir());
        let target = root
            .path()
            .join(".agents")
            .join("codex")
            .join("skills")
            .join("my-skill");
        seed_old_tree(&target, &old_tree());
        let mut new_files = BTreeMap::new();
        new_files.insert(PathBuf::from("SKILL.md"), b"new body\n".to_vec());

        let result =
            write_tree_atomically_with_recovery(&target, &new_files, &FailSwapInFs, |_| Ok(()));

        let err = result.expect_err("注入的换入失败应报错");
        assert!(
            err.to_string().contains("换入失败"),
            "错误应来自换入回滚路径：{err}"
        );
        assert!(
            trees_match(&target, &old_tree()),
            "换入失败后旧树应完整保留"
        );
        assert_eq!(sibling_names(&target), Vec::<String>::new());
    }

    #[test]
    fn swap_in_failure_restores_old_tree_at_project_scope_layout() {
        let root = must(tempdir());
        let target = root.path().join(".forge").join("skills").join("my-skill");
        seed_old_tree(&target, &old_tree());
        let mut new_files = BTreeMap::new();
        new_files.insert(PathBuf::from("SKILL.md"), b"new body\n".to_vec());

        let result =
            write_tree_atomically_with_recovery(&target, &new_files, &FailSwapInFs, |_| Ok(()));

        let err = result.expect_err("注入的换入失败应报错");
        assert!(
            err.to_string().contains("换入失败"),
            "错误应来自换入回滚路径：{err}"
        );
        assert!(
            trees_match(&target, &old_tree()),
            "换入失败后旧树应完整保留"
        );
        assert_eq!(sibling_names(&target), Vec::<String>::new());
    }

    #[test]
    fn recover_callback_failure_restores_old_tree() {
        let root = must(tempdir());
        let target = root.path().join("skills").join("my-skill");
        seed_old_tree(&target, &old_tree());
        let mut new_files = BTreeMap::new();
        new_files.insert(PathBuf::from("SKILL.md"), b"new body\n".to_vec());

        let result = write_tree_atomically_with_recovery(&target, &new_files, &RealFs, |_| {
            Err(io::Error::other("注入的补回失败"))
        });

        let err = result.expect_err("回调失败应报错");
        assert!(
            err.to_string().contains("换入失败"),
            "错误应来自回调回滚路径：{err}"
        );
        assert!(
            trees_match(&target, &old_tree()),
            "回调失败后旧树应完整保留"
        );
        assert_eq!(sibling_names(&target), Vec::<String>::new());
    }

    #[test]
    fn successful_swap_deletes_backup_and_writes_new_tree() {
        let root = must(tempdir());
        let target = root.path().join("skills").join("my-skill");
        seed_old_tree(&target, &old_tree());
        let mut new_files = BTreeMap::new();
        new_files.insert(PathBuf::from("SKILL.md"), b"new body\n".to_vec());

        must(write_tree_atomically_with_recovery(
            &target,
            &new_files,
            &RealFs,
            |_| Ok(()),
        ));

        assert_eq!(
            must(fs::read(target.join("SKILL.md"))),
            b"new body\n".to_vec(),
            "成功换入后落点应为新树"
        );
        assert_eq!(
            sibling_names(&target),
            Vec::<String>::new(),
            "成功换入后应删除备份目录，不应残留"
        );
    }
}
