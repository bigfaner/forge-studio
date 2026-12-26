use std::path::Path;

use super::helpers::folder_opener;
use super::*;
pub use crate::common::dialogs::{DocReadFailure, doc_failure_parts, doc_path_of, doc_rel_display};
pub use crate::studio_read::{
    DocTreeRow, doc_size_label, doc_tree_rows, doc_updated_label, read_doc_file,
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
    crate::studio_read::load_image_doc_file(root, rel_path, related)
}

#[must_use]
fn evidence_doc_file(root: &Path, artifact: &str, related: &[SharedString]) -> DocFile {
    if is_image_artifact(artifact) {
        return image_doc_file(root, artifact, related);
    }
    crate::studio_read::load_doc_file(root, artifact, "文档", related)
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
    pub fn open_doc_tree_file(&mut self, rel: &Path, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.slug.clone() else {
            return;
        };
        let project_key = self.project_key.clone();
        let rel = rel.to_path_buf();
        let task = cx.background_spawn(async move {
            crate::studio_read::load_doc_tree_file(&project_key, &slug, &rel)
        });
        cx.spawn(async move |this, cx| {
            let file = task.await;
            this.update_in(cx, |page, window, cx| {
                let state = DocSequenceState::new(
                    vec![file],
                    folder_opener(),
                    crate::studio_read::decode_image_file,
                    cx,
                );
                page.ins_doc = Some(state.clone());
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&state, window, cx)
                });
            })
            .ok();
        })
        .detach();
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
