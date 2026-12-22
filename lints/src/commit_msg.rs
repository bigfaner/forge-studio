use std::fs;
use std::path::{Path, PathBuf};

pub const COMMIT_MSG: &str = "commit-msg";
pub const EXPECTED_FORM: &str =
    "首行形式应为 `<type>(<owner>)!: subject` 或 `<slug>/<local_id>: subject`";

const COMMIT_TYPES: &[&str] = &[
    "feat", "fix", "refactor", "test", "docs", "specs", "chore", "lint", "build", "spike",
];
const DOC_RESERVED_OWNERS: &[&str] = &[
    "adr",
    "architecture",
    "references",
    "roadmap",
    "agents",
    "specs",
];
const INFRA_RESERVED_OWNERS: &[&str] = &[
    "lints",
    "hooks",
    "lock",
    "deps",
    "release",
    "workspace",
    "scripts",
    "gitignore",
];
const PASS_THROUGH_PREFIXES: &[&str] = &["Revert \"", "Merge ", "fixup! ", "squash! ", "amend! "];
const CRATES_DIR: &str = "crates";
const LINTS_DIR: &str = "lints";
// forge-lints crate 位于仓库根 lints/（单 crate 目录，包名与目录不同名），
// 故探针 `lints/forge-lints/Cargo.toml` 不存在，须以根清单 `lints/Cargo.toml` 特判；
// lints/ 若拆子 crate 再改为清单驱动。
const ROOT_LINT_CRATE_OWNER: &str = "forge-lints";
const SPECS_DIR: &str = ".forge/specs";
const SPIKES_DIR: &str = ".forge/spikes";

pub trait PathProbe {
    fn exists(&self, relative: &str) -> bool;
    fn entry_names(&self, dir: &str) -> Vec<String>;
}

#[derive(Debug)]
pub struct FsProbe {
    root: PathBuf,
}

impl FsProbe {
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

impl PathProbe for FsProbe {
    fn exists(&self, relative: &str) -> bool {
        self.root.join(relative).symlink_metadata().is_ok()
    }

    fn entry_names(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.root.join(dir)) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    }
}

#[derive(Debug)]
pub struct CommitMsgError {
    pub column: usize,
    pub message: String,
}

#[must_use]
pub fn repo_root_from(start: &Path) -> Option<PathBuf> {
    let mut dir = Some(start);
    while let Some(current) = dir {
        if current.join("Cargo.toml").is_file() && current.join("lints").is_dir() {
            return Some(current.to_path_buf());
        }
        dir = current.parent();
    }
    None
}

pub fn read_first_line(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("无法读取提交信息文件：{err}"))?;
    Ok(text.lines().next().unwrap_or_default().to_owned())
}

#[must_use]
pub fn check_commit_msg(first_line: &str, probe: &impl PathProbe) -> Vec<CommitMsgError> {
    if first_line.is_empty() {
        return vec![failure(1, "首行为空")];
    }
    if PASS_THROUGH_PREFIXES
        .iter()
        .any(|prefix| first_line.starts_with(prefix))
    {
        return Vec::new();
    }
    let Some((header, after_colon)) = first_line.split_once(':') else {
        return vec![failure(1, format!("缺少 `: ` 分隔；{EXPECTED_FORM}"))];
    };
    if after_colon.is_empty() {
        return vec![failure(first_line.chars().count() + 1, "subject 为空")];
    }
    if after_colon.strip_prefix(' ').is_none_or(str::is_empty) {
        return vec![failure(1, format!("缺少 `: ` 分隔；{EXPECTED_FORM}"))];
    }
    if let Some((typ, owners_body)) = header.split_once('(') {
        return check_typed(typ, owners_body, probe);
    }
    check_task_card(header, probe)
}

fn check_typed(typ: &str, owners_body: &str, probe: &impl PathProbe) -> Vec<CommitMsgError> {
    let owner_base_column = typ.chars().count() + 2;
    if !COMMIT_TYPES.contains(&typ) {
        return vec![failure(
            1,
            format!("type `{typ}` 不在允许枚举：{}", COMMIT_TYPES.join(" | ")),
        )];
    }
    let Some(owners_body) = owners_body
        .strip_suffix(")!")
        .or_else(|| owners_body.strip_suffix(')'))
    else {
        return vec![failure(1, format!("缺少 `(<owner>)` 段；{EXPECTED_FORM}"))];
    };

    let mut errors = Vec::new();
    for (index, owner) in owners_body.split(',').enumerate() {
        let owner = owner.trim();
        if owner.is_empty() {
            errors.push(failure(owner_base_column + index, "owner 段为空"));
            continue;
        }
        if let Err(message) = classify_owner(owner, probe) {
            errors.push(failure(owner_base_column + index, message));
        }
    }
    errors
}

fn check_task_card(header: &str, probe: &impl PathProbe) -> Vec<CommitMsgError> {
    if !header.contains('/') {
        return vec![failure(1, format!("缺少 owner；{EXPECTED_FORM}"))];
    }
    match classify_owner(header, probe) {
        Ok(()) => Vec::new(),
        Err(message) => vec![failure(1, message)],
    }
}

fn classify_owner(owner: &str, probe: &impl PathProbe) -> Result<(), String> {
    if DOC_RESERVED_OWNERS.contains(&owner) || INFRA_RESERVED_OWNERS.contains(&owner) {
        return Ok(());
    }
    if is_crate_owner(owner, probe) {
        return Ok(());
    }
    if probe.exists(&format!("{SPECS_DIR}/{owner}/spec.md")) {
        return Ok(());
    }
    if let Some((slug, id)) = owner.split_once('/') {
        if is_task_id(id) {
            if probe.exists(&format!("{SPECS_DIR}/{slug}/spec.md")) {
                return Ok(());
            }
            return Err(format!("任务卡 slug `{slug}` 不是已存在的 spec"));
        }
        return Err(format!(
            "任务卡 id `{id}` 不匹配：须为 `1.1` 形式的数字编号，或 `fix-1` / `arch-1` 形式的小写词加序号"
        ));
    }
    if let Some(name) = owner.strip_prefix("spike-") {
        if probe.exists(&format!("{SPIKES_DIR}/{name}")) {
            return Ok(());
        }
        return Err(format!("Spike 目录 `{SPIKES_DIR}/{name}/` 不存在"));
    }
    Err(format!("owner `{owner}` 不在允许集合"))
}

fn is_crate_owner(owner: &str, probe: &impl PathProbe) -> bool {
    // entry_names 精确匹配钉住大小写，防大小写不敏感文件系统放过错误大小写。
    for dir in [CRATES_DIR, LINTS_DIR] {
        if probe.entry_names(dir).iter().any(|name| name == owner)
            && probe.exists(&format!("{dir}/{owner}/Cargo.toml"))
        {
            return true;
        }
    }
    owner == ROOT_LINT_CRATE_OWNER && probe.exists(&format!("{LINTS_DIR}/Cargo.toml"))
}

fn is_task_id(id: &str) -> bool {
    if let Some((major, minor)) = id.split_once('.') {
        return is_digits(major) && is_digits(minor);
    }
    let segments: Vec<&str> = id.split('-').collect();
    match segments.split_last() {
        Some((serial, words)) => {
            is_digits(serial)
                && !words.is_empty()
                && words.iter().all(|word| is_lowercase_word(word))
        }
        None => false,
    }
}

fn is_lowercase_word(text: &str) -> bool {
    text.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit())
}

fn failure(column: usize, message: impl Into<String>) -> CommitMsgError {
    CommitMsgError {
        column,
        message: message.into(),
    }
}
