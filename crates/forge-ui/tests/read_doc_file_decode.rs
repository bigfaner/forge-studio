//! read_doc_file 解码与读失败分类：BOM UTF-16 LE/BE 解码为文本；
//! 读失败按 不存在 / 编码不支持 / 读取被拒 归类，不吞错。

use std::path::{Path, PathBuf};

use forge_ui::pages::project::spec_detail::docs::{DocReadFailure, read_doc_file};

fn join_rel(root: &Path, segments: &[&str]) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in segments {
        path.push(segment);
    }
    path
}

#[test]
fn utf8_text_is_returned_verbatim() {
    let root = tempfile::tempdir().unwrap();
    let file = join_rel(root.path(), &["docs", "note.md"]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "# 标题\n正文").unwrap();

    let (name, path, markdown, _size, updated) =
        read_doc_file(root.path(), "docs/note.md").expect("decode");

    assert_eq!(name, "note.md");
    assert_eq!(path, file);
    assert_eq!(markdown, "# 标题\n正文");
    let updated = updated.expect("读成功应带文件更新时间");
    assert_eq!(updated.len(), 16, "更新时间 = 本地短格式 YYYY-MM-DD HH:MM");
}

#[test]
fn utf16_le_bom_is_decoded_to_text() {
    let root = tempfile::tempdir().unwrap();
    let file = join_rel(root.path(), &["docs", "le.md"]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut bytes = vec![0xFF, 0xFE];
    for unit in "中文文档内容".encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&file, &bytes).unwrap();

    let (_name, _path, markdown, _size, _updated) =
        read_doc_file(root.path(), "docs/le.md").expect("decode");

    assert_eq!(markdown, "中文文档内容");
}

#[test]
fn utf16_be_bom_is_decoded_to_text() {
    let root = tempfile::tempdir().unwrap();
    let file = join_rel(root.path(), &["docs", "be.md"]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut bytes = vec![0xFE, 0xFF];
    for unit in "中文文档内容".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    std::fs::write(&file, &bytes).unwrap();

    let (_name, _path, markdown, _size, _updated) =
        read_doc_file(root.path(), "docs/be.md").expect("decode");

    assert_eq!(markdown, "中文文档内容");
}

#[test]
fn missing_file_is_classified_not_found() {
    let root = tempfile::tempdir().unwrap();

    let failure = read_doc_file(root.path(), "docs/absent.md").expect_err("missing");

    assert_eq!(failure, DocReadFailure::NotFound);
}

#[test]
fn non_text_bytes_without_bom_are_classified_unsupported_encoding() {
    let root = tempfile::tempdir().unwrap();
    let file = join_rel(root.path(), &["docs", "bin.dat"]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, [0x80, 0x81, 0x82]).unwrap();

    let failure = read_doc_file(root.path(), "docs/bin.dat").expect_err("non-text");

    assert_eq!(failure, DocReadFailure::UnsupportedEncoding);
}

#[cfg(windows)]
#[test]
fn exclusively_open_file_is_classified_read_denied() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = tempfile::tempdir().unwrap();
    let file = join_rel(root.path(), &["docs", "locked.md"]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "locked").unwrap();
    let _guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();

    let failure = read_doc_file(root.path(), "docs/locked.md").expect_err("denied");

    assert_eq!(failure, DocReadFailure::ReadDenied);
}
