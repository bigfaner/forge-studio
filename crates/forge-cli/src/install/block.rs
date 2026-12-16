//! 托管块：信条文本在 agent 应用指令文件里的追加、原位替换与按标记卸载。

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

pub(crate) const BEGIN: &str = "<!-- forge-studio:tenets v0 -->";
pub(crate) const END: &str = "<!-- /forge-studio:tenets -->";

#[derive(Debug)]
pub(crate) enum BlockError {
    Unpaired,
    Io(io::Error),
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BlockError::Unpaired => write!(f, "托管块标记不成对"),
            BlockError::Io(e) => write!(f, "托管块读写失败：{e}"),
        }
    }
}

/// 把正文包进首尾标记；正文自身的行尾换行归一为一个。
pub(crate) fn managed_block(content: &str) -> String {
    let body = content.trim_end_matches(['\n', '\r']);
    format!("{BEGIN}\n{body}\n{END}")
}

pub(crate) fn install(target: &Path, content: &str) -> Result<(), BlockError> {
    let existing = match fs::read_to_string(target) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(BlockError::Io(e)),
    };
    let updated = match locate(&existing)? {
        Some((start, end)) => {
            format!(
                "{}{}{}",
                &existing[..start],
                managed_block(content),
                &existing[end..]
            )
        }
        None if existing.is_empty() => format!("{}\n", managed_block(content)),
        None => format!("{}{}\n", existing, managed_block(content)),
    };
    write_atomic(target, &updated).map_err(BlockError::Io)
}

pub(crate) fn uninstall(target: &Path) -> Result<(), BlockError> {
    let text = match fs::read_to_string(target) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(BlockError::Io(e)),
    };
    let Some((start, end)) = locate(&text)? else {
        return Ok(());
    };
    let end = if text[end..].starts_with('\n') {
        end + 1
    } else {
        end
    };
    let updated = format!("{}{}", &text[..start], &text[end..]);
    if updated.trim().is_empty() {
        return fs::remove_file(target).map_err(BlockError::Io);
    }
    write_atomic(target, &updated).map_err(BlockError::Io)
}

/// 托管块的完整跨度（含首尾标记本身）；标记不成对、多于一对或次序颠倒都报错。
fn locate(text: &str) -> Result<Option<(usize, usize)>, BlockError> {
    let begin = text.find(BEGIN);
    let end = text.find(END);
    match (begin, end) {
        (None, None) => Ok(None),
        (Some(start), Some(end)) if end >= start => {
            let end = end + END.len();
            let after_first = &text[start + BEGIN.len()..];
            if after_first.contains(BEGIN) {
                Err(BlockError::Unpaired)
            } else {
                Ok(Some((start, end)))
            }
        }
        _ => Err(BlockError::Unpaired),
    }
}

pub(crate) fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&tmp, content)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}
