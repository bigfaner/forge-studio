#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Supported,
    Unsupported(&'static str),
    KnownFlawed,
}

const UNSUPPORTED: &[(&str, &str)] = &[("radar-beta", "库未实现 radar-beta，输出空白画布")];
const KNOWN_FLAWED: &str = "architecture-beta";
const SUPPORTED: &[&str] = &[
    "flowchart",
    "graph",
    "sequenceDiagram",
    "classDiagram",
    "stateDiagram",
    "stateDiagram-v2",
    "erDiagram",
    "pie",
    "gantt",
    "journey",
    "timeline",
    "mindmap",
    "gitGraph",
    "xychart-beta",
    "quadrantChart",
    "sankey-beta",
    "kanban",
    "C4Context",
    "block-beta",
    "requirementDiagram",
    "zenuml",
    "packet-beta",
    "treemap",
];

#[must_use]
pub fn classify(source: &str) -> Verdict {
    let head = source
        .lines()
        .map(str::trim_start)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let keyword = head.split_whitespace().next().unwrap_or("");
    if let Some((_, reason)) = UNSUPPORTED.iter().find(|(name, _)| name == &keyword) {
        return Verdict::Unsupported(reason);
    }
    if keyword == KNOWN_FLAWED {
        return Verdict::KnownFlawed;
    }
    if SUPPORTED.contains(&keyword) {
        return Verdict::Supported;
    }
    Verdict::Unsupported("无法识别图类型")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flowchart_is_supported() {
        assert_eq!(classify("flowchart LR\n A --> B"), Verdict::Supported);
        assert_eq!(classify("sequenceDiagram\n A->>B: hi"), Verdict::Supported);
    }

    #[test]
    fn radar_beta_is_unsupported() {
        assert!(matches!(
            classify("radar-beta\naxis a, b"),
            Verdict::Unsupported(_)
        ));
    }

    #[test]
    fn unrecognized_type_is_unsupported() {
        assert!(matches!(
            classify("hello world"),
            Verdict::Unsupported("无法识别图类型")
        ));
        assert!(matches!(
            classify(""),
            Verdict::Unsupported("无法识别图类型")
        ));
    }

    #[test]
    fn architecture_beta_is_known_flawed_but_rendered() {
        assert_eq!(classify("architecture-beta\n a:b"), Verdict::KnownFlawed);
    }
}
