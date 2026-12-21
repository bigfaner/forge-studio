use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::Diagnostic;

pub const COMMENT_DENSITY: &str = "comment-density";
pub const MOJIBAKE: &str = "mojibake";

/// UTF-8 被按 GBK 误解码后的典型特征串：正常中文里几乎不出现的连续组合。
const MOJIBAKE_MARKERS: [&str; 8] = ["鈥", "锟", "鏍", "涓", "銆", "鐨", "鍦", "璇"];

// 规则自身与它的用例必须写出特征串字面量，只能按路径豁免。
const MARKER_DEFINITION_FILES: [&str; 2] =
    ["lints/src/comment_density.rs", "lints/tests/self_test.rs"];

fn is_marker_definition_file(rel: &str) -> bool {
    MARKER_DEFINITION_FILES.contains(&rel)
}

/// 乱码检测：替换字符，或 GBK 误解码特征串。成因是文件被按错误编码读入又写回。
#[must_use]
pub fn mojibake_diagnostic(rel_path: &str, text: &str) -> Option<Diagnostic> {
    let marker = text
        .chars()
        .any(|ch| ch == '\u{FFFD}')
        .then_some("\u{FFFD}")
        .or_else(|| {
            MOJIBAKE_MARKERS
                .iter()
                .find(|m| text.contains(**m))
                .copied()
        })?;
    Some(Diagnostic {
        rule: MOJIBAKE,
        location: rel_path.to_owned(),
        message: format!("文件含乱码特征串 {marker:?}（UTF-8 被按 GBK 读写）"),
        note: Some("统计口径：U+FFFD 替换字符，或 GBK 误解码特征串".to_owned()),
        help: "用 edit / write 工具按 UTF-8 重写该文件；不要用 shell 命令整文件重写源码（见 docs/conventions/windows.md）".to_owned(),
    })
}

const INLINE_COMMENT_RULE: &str = "id: comment\nlanguage: Rust\nrule:\n  any:\n    - kind: line_comment\n    - kind: block_comment\n";

const SCAN_ROOTS: [&str; 2] = ["crates", "lints"];
const SKIP_DIRS: [&str; 2] = ["target", "node_modules"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentStats {
    pub comment_lines: usize,
    pub non_empty_lines: usize,
}

impl CommentStats {
    #[must_use]
    pub const fn max_allowed(self) -> usize {
        let five_percent = self.non_empty_lines / 20;
        if five_percent > 1 { five_percent } else { 1 }
    }

    #[must_use]
    pub const fn exceeds_limit(self) -> bool {
        self.comment_lines > self.max_allowed()
    }
}

#[derive(Debug, Deserialize)]
struct AstGrepMatch {
    file: String,
    range: AstGrepRange,
}

#[derive(Debug, Deserialize)]
struct AstGrepRange {
    #[serde(rename = "byteOffset")]
    byte_offset: AstGrepByteOffset,
}

#[derive(Debug, Deserialize)]
struct AstGrepByteOffset {
    start: usize,
    end: usize,
}

#[must_use]
pub fn count_comment_lines(text: &str, spans: &[ByteSpan]) -> CommentStats {
    let mut masked = text.as_bytes().to_vec();
    for &span in spans {
        let end = span.end.min(masked.len());
        let start = span.start.min(end);
        for byte in &mut masked[start..end] {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = b' ';
            }
        }
    }
    let masked_str = String::from_utf8_lossy(&masked);
    let mut comment_lines = 0usize;
    let mut non_empty_lines = 0usize;
    for (raw, clean) in text.lines().zip(masked_str.lines()) {
        if raw.trim().is_empty() {
            continue;
        }
        non_empty_lines += 1;
        if clean.trim().is_empty() {
            comment_lines += 1;
        }
    }
    CommentStats {
        comment_lines,
        non_empty_lines,
    }
}

pub fn check_comment_density(
    workspace_root: &Path,
    ast_grep_bin: &str,
) -> Result<Vec<Diagnostic>, String> {
    let files = collect_rust_files(workspace_root)?;
    let spans_by_file = collect_comment_spans(workspace_root, ast_grep_bin)?;
    let mut diagnostics = Vec::new();

    for abs_path in files {
        let rel = relative_posix(workspace_root, &abs_path);
        let text = fs::read_to_string(&abs_path)
            .map_err(|err| format!("无法读取 {rel} 以统计注释密度：{err}"))?;
        let spans = spans_by_file.get(&rel).map_or(&[][..], Vec::as_slice);
        let stats = count_comment_lines(&text, spans);
        if let Some(diag) = diagnostic_for_stats(&rel, stats) {
            diagnostics.push(diag);
        }
        if is_marker_definition_file(&rel) {
            continue;
        }
        if let Some(diag) = mojibake_diagnostic(&rel, &text) {
            diagnostics.push(diag);
        }
    }

    Ok(diagnostics)
}

#[must_use]
pub fn diagnostic_for_stats(rel_path: &str, stats: CommentStats) -> Option<Diagnostic> {
    if !stats.exceeds_limit() {
        return None;
    }
    let limit = stats.max_allowed();
    let ratio_tenths = (stats.comment_lines * 1000)
        .checked_div(stats.non_empty_lines)
        .unwrap_or(0);
    let whole = ratio_tenths / 10;
    let frac = ratio_tenths % 10;
    Some(Diagnostic {
        rule: COMMENT_DENSITY,
        location: rel_path.to_owned(),
        message: format!(
            "纯注释行 {} 超过上限 {}（非空行 {} 的 5%，实测占比 {}.{}%）",
            stats.comment_lines, limit, stats.non_empty_lines, whole, frac
        ),
        note: Some("统计口径：纯注释行（含 //、///、//!、/* */），带代码的尾随注释不计".to_owned()),
        help: "删去复述代码、类型签名或错误传播的冗余注释；靠命名、类型与函数拆分自解释，仅保留代码无法表达的「为什么」".to_owned(),
    })
}

fn collect_comment_spans(
    workspace_root: &Path,
    ast_grep_bin: &str,
) -> Result<BTreeMap<String, Vec<ByteSpan>>, String> {
    let targets: Vec<&str> = SCAN_ROOTS
        .into_iter()
        .filter(|dir| workspace_root.join(dir).is_dir())
        .collect();
    if targets.is_empty() {
        return Ok(BTreeMap::new());
    }

    let mut cmd = Command::new(ast_grep_bin);
    cmd.args([
        "scan",
        "--inline-rules",
        INLINE_COMMENT_RULE,
        "--json=compact",
    ])
    .args(&targets)
    .current_dir(workspace_root);

    let output = cmd
        .output()
        .map_err(|err| format!("无法执行 `{ast_grep_bin}` 提取注释区间：{err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{ast_grep_bin}` 提取注释区间失败：\n{}",
            stderr.trim()
        ));
    }

    let matches: Vec<AstGrepMatch> = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("解析 `ast-grep` 注释 JSON 失败：{err}"))?;
    let mut grouped: BTreeMap<String, Vec<ByteSpan>> = BTreeMap::new();
    for item in matches {
        let key = item.file.replace('\\', "/");
        grouped.entry(key).or_default().push(ByteSpan {
            start: item.range.byte_offset.start,
            end: item.range.byte_offset.end,
        });
    }
    Ok(grouped)
}

fn collect_rust_files(workspace_root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for dir_name in SCAN_ROOTS {
        let root = workspace_root.join(dir_name);
        if root.is_dir() {
            walk_rust_files(&root, &mut out)?;
        }
    }
    out.sort();
    Ok(out)
}

fn walk_rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|err| format!("无法读取目录 {}：{err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("读取目录项失败 {}：{err}", dir.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str) {
            continue;
        }
        if path.is_dir() {
            walk_rust_files(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn relative_posix(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
