use std::path::{Component, Path};

use super::CapabilityError;
use crate::assets::{EXPERTS, SKILLS};

pub(crate) fn validate_name(name: &str) -> Result<(), CapabilityError> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(CapabilityError::InvalidName)
    }
}

pub(crate) fn check_component(name: &str) -> Result<(), CapabilityError> {
    let rejected = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', ':', '\0'])
        || is_windows_reserved(name)
        || name.ends_with(['.', ' ']);
    if rejected {
        Err(CapabilityError::InvalidName)
    } else {
        Ok(())
    }
}

fn is_windows_reserved(name: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
    let upper = stem.to_ascii_uppercase();
    RESERVED.contains(&upper.as_str())
}

pub(crate) fn check_duplicates(name: &str) -> Result<(), CapabilityError> {
    let builtin = SKILLS
        .iter()
        .chain(EXPERTS.iter())
        .any(|(builtin_name, _)| *builtin_name == name);
    if builtin {
        Err(CapabilityError::DuplicateName)
    } else {
        Ok(())
    }
}

pub(crate) fn validate_rel_path(rel: &Path) -> Result<(), CapabilityError> {
    let text = rel.to_str().ok_or(CapabilityError::InvalidRelPath)?;
    if text.is_empty() || rel.is_absolute() {
        return Err(CapabilityError::InvalidRelPath);
    }
    for component in rel.components() {
        match component {
            Component::Normal(segment) => {
                let segment = segment.to_str().ok_or(CapabilityError::InvalidRelPath)?;
                check_component(segment).map_err(|_| CapabilityError::InvalidRelPath)?;
            }
            _ => return Err(CapabilityError::InvalidRelPath),
        }
    }
    if text.split(['/', '\\']).any(str::is_empty) {
        return Err(CapabilityError::InvalidRelPath);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const NAME_INVALID: &str = "ERR_CAPABILITY_NAME_INVALID";

    #[test]
    fn valid_names_pass() {
        for name in ["a", "my-skill", "skill-2", "x9-y"] {
            validate_name(name).unwrap_or_else(|_| panic!("{name} 应通过"));
        }
    }

    #[test]
    fn invalid_names_reject_with_exact_code() {
        for name in ["..", "My-Skill", "my_skill", "", "技能", "C:skills", "/abs"] {
            let err = validate_name(name).expect_err(name);
            assert_eq!(err.code(), NAME_INVALID, "{name} 应以名称错误拒绝");
        }
    }

    #[test]
    fn check_component_rejects_path_unsafe_names() {
        for name in [
            "", ".", "..", "a/b", "a\\b", "a:b", "a ", "a.", "CON", "con.txt", "LPT9", "NUL.md",
            "COM1",
        ] {
            let err = check_component(name).expect_err(name);
            assert_eq!(err.code(), NAME_INVALID, "{name} 应以名称错误拒绝");
        }
    }

    #[test]
    fn check_component_allows_single_segment_names_of_any_case_or_charset() {
        for name in [
            "my-skill",
            "My-Skill",
            "技能",
            "my_skill",
            "a b",
            "..a",
            "a..b",
            "control",
            "auxiliary",
        ] {
            check_component(name).unwrap_or_else(|_| panic!("{name} 应通过"));
        }
    }

    #[test]
    fn builtin_names_are_duplicates() {
        assert_eq!(
            check_duplicates("grilling").unwrap_err().code(),
            "ERR_CAPABILITY_NAME_DUPLICATE"
        );
        assert_eq!(
            check_duplicates("architect").unwrap_err().code(),
            "ERR_CAPABILITY_NAME_DUPLICATE"
        );
        check_duplicates("my-skill").unwrap();
    }

    #[test]
    fn valid_rel_paths_pass() {
        for rel in ["SKILL.md", "sub/dir/file.md", "a/b"] {
            validate_rel_path(Path::new(rel)).unwrap_or_else(|_| panic!("{rel} 应通过"));
        }
    }

    #[test]
    fn out_of_bounds_rel_paths_reject_with_exact_code() {
        let rel_invalid = "ERR_CAPABILITY_REL_PATH_INVALID";
        for rel in ["..", "../x", "a/../b", "/abs", "C:\\x", "a//b", "a/", ""] {
            let err = validate_rel_path(Path::new(rel)).expect_err(rel);
            assert_eq!(err.code(), rel_invalid, "{rel} 应以越界错误拒绝");
        }
    }
}
