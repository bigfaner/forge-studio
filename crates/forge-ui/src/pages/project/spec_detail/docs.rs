use std::path::{Path, PathBuf};

use super::helpers::folder_opener;
use super::*;
pub use crate::common::dialogs::{
    DocReadFailure, doc_failure_parts, doc_path_of, doc_rel_display, doc_size_label,
    doc_updated_label, read_doc_file,
};

/// 序列只来自读模型 `goals[].acs[].tasks[].artifacts`，装配期不取结算。
#[must_use]
pub fn evidence_sequence(card: &SpecDetailCard, goal_index: usize, ac_index: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    card.goals
        .get(goal_index)
        .and_then(|goal| goal.acs.get(ac_index))
        .map_or_default(|ac| {
            ac.tasks
                .iter()
                .flat_map(|reference| reference.artifacts.iter())
                .filter(|artifact| seen.insert((*artifact).clone()))
                .cloned()
                .collect()
        })
}

fn image_doc_file(root: &Path, rel_path: &str, related: &[SharedString]) -> DocFile {
    let path = doc_path_of(root, rel_path);
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let markdown = format!("![{name}]({})", path.display());
    let updated = doc_updated_label(&path).unwrap_or_else(|| "—".to_owned());
    let size = doc_size_label(&path);
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from("图片"),
        updated: SharedString::from(updated),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

/// 产物 → 文档序列条目：图片产物按绝对路径图片引用直接装配（二进制不走文本
/// 解码），更新时间与大小取文件元数据；文本产物读失败按分类落占位文案。
#[must_use]
fn evidence_doc_file(root: &Path, artifact: &str, related: &[SharedString]) -> DocFile {
    if is_image_artifact(artifact) {
        return image_doc_file(root, artifact, related);
    }
    let (name, path, markdown, size, updated) = read_doc_file(root, artifact)
        .unwrap_or_else(|failure| doc_failure_parts(root, artifact, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from("文档"),
        updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

/// 目录树行：rel 为规格目录下的相对路径，层级由 `Path::components` 数决定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocTreeRow {
    pub rel: PathBuf,
    pub name: SharedString,
    pub is_dir: bool,
}

impl DocTreeRow {
    /// 缩进层级 = 相对路径组件数 − 1（自身文件/目录名不计）。
    #[must_use]
    pub fn depth(&self) -> usize {
        self.rel.components().count().saturating_sub(1)
    }
}

/// 递归展开规格目录下全部文件（含非 md）：目录在前、同名按名称序、深度优先平铺。
/// 目录不存在视为空目录；其余读取失败返回 `Err` 供界面渲染失败占位与重试。
pub fn doc_tree_rows(spec_dir: &Path) -> std::io::Result<Vec<DocTreeRow>> {
    let mut rows = Vec::new();
    match std::fs::read_dir(spec_dir) {
        Ok(entries) => collect_doc_tree_entries(spec_dir, Path::new(""), entries, &mut rows)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    }
    Ok(rows)
}

fn collect_doc_tree(dir: &Path, rel: &Path, rows: &mut Vec<DocTreeRow>) -> std::io::Result<()> {
    let entries = std::fs::read_dir(dir)?;
    collect_doc_tree_entries(dir, rel, entries, rows)
}

fn collect_doc_tree_entries(
    dir: &Path,
    rel: &Path,
    entries: std::fs::ReadDir,
    rows: &mut Vec<DocTreeRow>,
) -> std::io::Result<()> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let child_rel = rel.join(entry.file_name());
        if entry.path().is_dir() {
            dirs.push(child_rel);
        } else {
            files.push(child_rel);
        }
    }
    let by_name = |a: &PathBuf, b: &PathBuf| a.file_name().cmp(&b.file_name());
    dirs.sort_by(by_name);
    files.sort_by(by_name);
    for child_rel in dirs {
        rows.push(DocTreeRow {
            name: file_label(&child_rel),
            rel: child_rel.clone(),
            is_dir: true,
        });
        // 物理目录按末段下钻（child_rel 是全量相对路径，直接 join 会重复拼接祖先段）。
        collect_doc_tree(
            &dir.join(child_rel.file_name().unwrap_or(child_rel.as_os_str())),
            &child_rel,
            rows,
        )?;
    }
    for child_rel in files {
        rows.push(DocTreeRow {
            name: file_label(&child_rel),
            rel: child_rel.clone(),
            is_dir: false,
        });
    }
    Ok(())
}

fn file_label(rel: &Path) -> SharedString {
    SharedString::from(rel.file_name().map_or_else(
        || rel.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    ))
}

/// 右栏盒③文档条目 → 文档序列单文件（kind = 规格 / 设计，读失败按分类落占位文案）。
#[must_use]
fn ins_doc_file(root: &Path, rel_path: &str, kind: &str) -> DocFile {
    let (name, path, markdown, size, updated) = read_doc_file(root, rel_path)
        .unwrap_or_else(|failure| doc_failure_parts(root, rel_path, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(kind.to_owned()),
        updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
        size: SharedString::from(size),
        related: Vec::new(),
    }
}

/// 证据 chip 点击 → 文档序列弹窗装配：related = 「关联 AC」「关联任务」。
#[must_use]
pub fn evidence_doc_files(
    root: &Path,
    card: &SpecDetailCard,
    goal_index: usize,
    ac_index: usize,
) -> (Vec<DocFile>, Vec<SharedString>) {
    let related = match card
        .goals
        .get(goal_index)
        .and_then(|goal| goal.acs.get(ac_index))
    {
        Some(ac) => {
            let task_ids: Vec<String> = ac
                .tasks
                .iter()
                .filter_map(|reference| {
                    card.tasks
                        .iter()
                        .find(|task| task.id == reference.task_id)
                        .map(|task| task.local_id.clone())
                })
                .collect();
            let mut related = vec![SharedString::from(format!(
                "关联 AC {}",
                ac_label(goal_index, ac_index)
            ))];
            if !task_ids.is_empty() {
                related.push(SharedString::from(format!(
                    "关联任务 {}",
                    task_ids.join("、")
                )));
            }
            related
        }
        None => Vec::new(),
    };
    let files = evidence_sequence(card, goal_index, ac_index)
        .iter()
        .map(|artifact| evidence_doc_file(root, artifact, &related))
        .collect();
    (files, related)
}

impl SpecDetailPage {
    /// 目录树文件行点击 → 文档序列弹窗（单文件；rel 为规格目录下相对路径）。
    pub fn open_doc_tree_file(&mut self, rel: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.slug.clone() else {
            return;
        };
        let root = spec_dir_root(&self.project_key).join(&slug);
        let rel_str = rel.to_string_lossy();
        let file = if is_image_artifact(&rel_str) {
            image_doc_file(&root, &rel_str, &[])
        } else {
            ins_doc_file(&root, &rel_str, "文档")
        };
        let state = DocSequenceState::new(vec![file], folder_opener(), cx);
        self.ins_doc = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_doc_file_preserves_size_and_updated_metadata() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("shot.png");
        let bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        std::fs::write(&path, &bytes).expect("write image");

        let file = image_doc_file(dir.path(), "shot.png", &[]);

        assert_eq!(file.kind.as_ref(), "图片");
        assert_eq!(file.size.as_ref(), format!("{} B", bytes.len()));
        assert_ne!(file.updated.as_ref(), "—");
        assert_eq!(
            file.markdown.as_ref(),
            format!("![shot.png]({})", path.display())
        );
    }
}
