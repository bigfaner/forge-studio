//! 任务产物文档：把结算证据里的产物路径装配成文档序列并打开弹窗，供 spec_detail 与路线图页注入任务详情浮层。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{App, SharedString, Window};

use crate::common::dialogs::{DocFile, open_doc_sequence};
use crate::common::widgets::is_image_artifact;
use crate::studio_read::{
    decision_doc_root_in, decode_image_file, load_doc_file, load_image_doc_file, studio_forge_root,
};

fn doc_kind_label(artifact: &str) -> &'static str {
    match Path::new(artifact)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
    {
        ext if ext.eq_ignore_ascii_case("log") => "日志",
        ext if ext.eq_ignore_ascii_case("md") => "报告",
        _ => "文件",
    }
}

pub(crate) fn task_artifact_docs(
    forge_root: &Path,
    project_key: &str,
    task_label: &str,
    files: &[String],
) -> Vec<DocFile> {
    let root = decision_doc_root_in(forge_root, project_key);
    let related = vec![SharedString::from(format!("关联任务 {task_label}"))];
    files
        .iter()
        .map(|artifact| {
            if is_image_artifact(artifact) {
                load_image_doc_file(&root, artifact, &related)
            } else {
                load_doc_file(&root, artifact, doc_kind_label(artifact), &related)
            }
        })
        .collect()
}

pub(crate) fn open_task_artifacts(
    project_key: &str,
    task_label: &str,
    files: &[String],
    start_index: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let forge_root = studio_forge_root(cx);
    let docs = task_artifact_docs(&forge_root, project_key, task_label, files);
    let opener = cx
        .try_global::<crate::common::opener::FolderOpenerHandle>()
        .map(|handle| Arc::clone(&handle.0));
    open_doc_sequence(
        docs,
        start_index,
        move |path, window, cx| {
            if let Some(opener) = opener.as_ref() {
                opener(path, window, cx);
            }
        },
        decode_image_file,
        window,
        cx,
    );
}
