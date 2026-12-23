use std::path::{Path, PathBuf};

use super::*;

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

#[must_use]
fn doc_path_of(root: &Path, rel_path: &str) -> PathBuf {
    Path::new(rel_path)
        .components()
        .fold(root.to_path_buf(), |path, component| {
            path.join(component.as_os_str())
        })
} // 组件重建使分隔符随 OS（spec_docs 落库的 rel_path 以 '/' 记载）

/// 读失败分类：不存在 / 编码不支持 / 读取被拒。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocReadFailure {
    NotFound,
    UnsupportedEncoding,
    ReadDenied,
}

fn classify_io_error(error: &std::io::Error) -> DocReadFailure {
    match error.kind() {
        std::io::ErrorKind::NotFound => DocReadFailure::NotFound,
        _ => DocReadFailure::ReadDenied,
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String, DocReadFailure> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(DocReadFailure::UnsupportedEncoding);
    }
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes(*pair)
            } else {
                u16::from_be_bytes(*pair)
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|_| DocReadFailure::UnsupportedEncoding)
}

fn decode_doc_text(bytes: &[u8]) -> Result<String, DocReadFailure> {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => decode_utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => decode_utf16(rest, false),
        _ => String::from_utf8(bytes.to_vec()).map_err(|_| DocReadFailure::UnsupportedEncoding),
    }
}

#[must_use]
pub fn doc_rel_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

#[must_use]
fn doc_failure_text(root: &Path, rel_path: &str, failure: DocReadFailure) -> String {
    let rel = doc_rel_display(root, &doc_path_of(root, rel_path));
    match failure {
        DocReadFailure::NotFound => format!("文档未找到：{rel}"),
        DocReadFailure::UnsupportedEncoding => format!("文档编码不支持，无法预览：{rel}"),
        DocReadFailure::ReadDenied => format!("文档读取被拒：{rel}"),
    }
}

/// 缺失走「文档未找到」占位——空数据与读失败可区分（走查复用同一装配入口）。
#[must_use]
pub fn doc_failure_parts(
    root: &Path,
    rel_path: &str,
    failure: DocReadFailure,
) -> (String, PathBuf, String, String) {
    let path = doc_path_of(root, rel_path);
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    (
        name,
        path,
        doc_failure_text(root, rel_path, failure),
        "—".to_owned(),
    )
}

/// 读失败按 `DocReadFailure` 分类上抛，不吞错；正文支持 BOM UTF-16 LE/BE 解码。
pub fn read_doc_file(
    root: &Path,
    rel_path: &str,
) -> Result<(String, PathBuf, String, String), DocReadFailure> {
    let path = doc_path_of(root, rel_path);
    let bytes = std::fs::read(&path).map_err(|error| classify_io_error(&error))?;
    let markdown = decode_doc_text(&bytes)?;
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = std::fs::metadata(&path)
        .map_or_else(|_| "—".to_owned(), |meta| format!("{} B", meta.len()));
    Ok((name, path, markdown, size))
}

/// 产物 → 文档序列条目：读失败按分类落占位文案；元信息经 related 带「关联 AC」「关联任务」。
#[must_use]
fn evidence_doc_file(root: &Path, artifact: &str, related: &[SharedString]) -> DocFile {
    let (name, path, markdown, size) = read_doc_file(root, artifact)
        .unwrap_or_else(|failure| doc_failure_parts(root, artifact, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(if crate::common::widgets::is_image_artifact(artifact) {
            "图片"
        } else {
            "文档"
        }),
        updated: SharedString::from("—"),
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
#[must_use]
pub fn doc_tree_rows(spec_dir: &Path) -> Vec<DocTreeRow> {
    let mut rows = Vec::new();
    collect_doc_tree(spec_dir, Path::new(""), &mut rows);
    rows
}

fn collect_doc_tree(dir: &Path, rel: &Path, rows: &mut Vec<DocTreeRow>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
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
        );
    }
    for child_rel in files {
        rows.push(DocTreeRow {
            name: file_label(&child_rel),
            rel: child_rel.clone(),
            is_dir: false,
        });
    }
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
    let (name, path, markdown, size) = read_doc_file(root, rel_path)
        .unwrap_or_else(|failure| doc_failure_parts(root, rel_path, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(kind.to_owned()),
        updated: SharedString::from("—"),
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
        let root_rel = Path::new(".forge").join("specs").join(slug).join(rel);
        let kind = if crate::common::widgets::is_image_artifact(&root_rel.to_string_lossy()) {
            "图片"
        } else {
            "文档"
        };
        let file = ins_doc_file(
            &decision_doc_root(&self.project_key),
            &root_rel.to_string_lossy(),
            kind,
        );
        let state = DocSequenceState::new(vec![file], |_, _, _| (), cx);
        self.ins_doc = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }
}
