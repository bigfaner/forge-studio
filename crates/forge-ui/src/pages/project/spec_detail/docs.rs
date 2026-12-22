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

/// 缺失走「文档未找到」占位——空数据与读失败可区分。
#[must_use]
fn read_doc_file(root: &Path, rel_path: &str) -> (String, PathBuf, String, String) {
    let path = doc_path_of(root, rel_path);
    let markdown =
        std::fs::read_to_string(&path).unwrap_or_else(|_| format!("（文档未找到：{rel_path}）"));
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = std::fs::metadata(&path)
        .map_or_else(|_| "—".to_owned(), |meta| format!("{} B", meta.len()));
    (name, path, markdown, size)
}

/// 产物 → 文档序列条目：文件缺失走「文档未找到」占位；元信息经 related 带「关联 AC」「关联任务」。
#[must_use]
fn evidence_doc_file(root: &Path, artifact: &str, related: &[SharedString]) -> DocFile {
    let (name, path, markdown, size) = read_doc_file(root, artifact);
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

/// 设计取规格同目录 design.md（约定落在规格旁）；无规格行时整盒为空。
#[must_use]
pub fn inspector_doc_entries(docs: &[DocRef]) -> Vec<(SharedString, String)> {
    let Some(spec) = docs.iter().find(|doc| doc.name == "spec.md") else {
        return Vec::new();
    };
    let design_path = if spec.dir.is_empty() {
        "design.md".to_owned()
    } else {
        format!("{}/design.md", spec.dir)
    };
    vec![
        ("规格".into(), spec.path.clone()),
        ("设计".into(), design_path),
    ]
}

/// 右栏盒③文档条目 → 文档序列单文件（kind = 规格 / 设计，读盘缺失走占位）。
#[must_use]
fn ins_doc_file(root: &Path, rel_path: &str, kind: &str) -> DocFile {
    let (name, path, markdown, size) = read_doc_file(root, rel_path);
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
    /// 盒③文档行点击 → 文档序列弹窗（单文件，ui-usage §3.7）。
    pub fn open_ins_doc(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let Some((kind, rel_path)) = inspector_doc_entries(&card.inspector.docs)
            .into_iter()
            .nth(index)
        else {
            return;
        };
        let file = ins_doc_file(&decision_doc_root(&self.project_key), &rel_path, &kind);
        let state = DocSequenceState::new(vec![file], |_, _, _| (), cx);
        self.ins_doc = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }
}
