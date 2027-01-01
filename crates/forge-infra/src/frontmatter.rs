#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontmatterParts<'a> {
    pub opening: &'a str,
    pub frontmatter: &'a str,
    pub closing_and_body: &'a str,
    pub body: &'a str,
}

#[must_use]
pub fn split_parts(source: &str) -> Option<FrontmatterParts<'_>> {
    let (opening, rest) = if let Some(rest) = source.strip_prefix("---\r\n") {
        ("---\r\n", rest)
    } else {
        ("---\n", source.strip_prefix("---\n")?)
    };

    let earliest = ["\r\n---\r\n", "\n---\n", "\r\n---\n", "\n---\r\n"]
        .into_iter()
        .filter_map(|delim| rest.find(delim).map(|pos| (pos, delim.len())))
        .min_by_key(|(pos, _)| *pos);

    if let Some((pos, len)) = earliest {
        return Some(FrontmatterParts {
            opening,
            frontmatter: &rest[..pos],
            closing_and_body: &rest[pos..],
            body: &rest[pos + len..],
        });
    }

    for suffix in ["\r\n---", "\n---"] {
        if let Some(frontmatter) = rest.strip_suffix(suffix) {
            return Some(FrontmatterParts {
                opening,
                frontmatter,
                closing_and_body: &rest[frontmatter.len()..],
                body: "",
            });
        }
    }

    None
}

#[must_use]
pub fn split(source: &str) -> Option<(&str, &str)> {
    let parts = split_parts(source)?;
    Some((parts.frontmatter, parts.body))
}

#[must_use]
pub fn field<'a>(source: &'a str, key: &str) -> Option<&'a str> {
    let (frontmatter, _) = split(source)?;
    frontmatter.lines().find_map(|line| {
        line.split_once(':')
            .filter(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lf_and_crlf_frontmatter() {
        let lf = "---\nname: demo\ndescription: lf\n---\nbody\n";
        assert_eq!(split(lf), Some(("name: demo\ndescription: lf", "body\n")));
        assert_eq!(field(lf, "name"), Some("demo"));

        let crlf = "---\r\nname: demo\r\ndescription: crlf\r\n---\r\nbody\r\n";
        assert_eq!(
            split(crlf),
            Some(("name: demo\r\ndescription: crlf", "body\r\n"))
        );
        assert_eq!(field(crlf, "description"), Some("crlf"));
    }

    #[test]
    fn splits_eof_closing_delimiter_and_rejects_malformed() {
        let eof_crlf = "---\r\nname: demo\r\n---";
        assert_eq!(split(eof_crlf), Some(("name: demo", "")));

        assert_eq!(split("no frontmatter"), None);
        assert_eq!(split("---\nname: demo\n----\nbody\n"), None);
        assert_eq!(split("---\r\nname: demo\r\nunclosed"), None);
    }

    #[test]
    fn split_parts_preserves_earliest_delimiter_for_rewrite() {
        let text = "---\r\nname: old\r\n---\r\n# Title\r\n\r\n---\r\n";
        let parts = split_parts(text).expect("parts");
        assert_eq!(parts.opening, "---\r\n");
        assert_eq!(parts.frontmatter, "name: old");
        assert_eq!(parts.closing_and_body, "\r\n---\r\n# Title\r\n\r\n---\r\n");
        assert_eq!(parts.body, "# Title\r\n\r\n---\r\n");
    }
}
