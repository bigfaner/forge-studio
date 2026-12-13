use super::WorktreeError;

pub fn validate_include_path(path: &str) -> Result<(), WorktreeError> {
    if is_absolute(path) {
        return Err(WorktreeError::IncludePathAbsolute);
    }
    if path.split(['/', '\\']).any(|segment| segment == "..") {
        return Err(WorktreeError::IncludePathTraversal);
    }
    Ok(())
}

fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes[0] == b'/' || bytes[0] == b'\\' {
        return true;
    }
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_absolute_universe() {
        let cases = [
            "/etc/a",
            r"\abs",
            r"C:\a",
            "C:/a",
            r"\\srv\sh\a",
            "//srv/sh/a",
            "C:",
            "c:/a",
        ];
        for path in cases {
            let err = validate_include_path(path).expect_err(path);
            assert_eq!(err.code(), "ERR_INCLUDE_PATH_ABSOLUTE", "path={path:?}");
        }
    }

    #[test]
    fn rejects_traversal_universe() {
        let cases = [r"..\x", "a/../b", r"a\..\b", "a/b/../../c", ".."];
        for path in cases {
            let err = validate_include_path(path).expect_err(path);
            assert_eq!(err.code(), "ERR_INCLUDE_PATH_TRAVERSAL", "path={path:?}");
        }
    }

    #[test]
    fn allows_legal_relative_paths() {
        for path in [
            "a..b",
            "..hidden/a",
            "a/b.txt",
            "feature/x",
            ".forge/config.yaml",
        ] {
            validate_include_path(path).unwrap_or_else(|_| panic!("path={path:?} 应放行"));
        }
    }
}
