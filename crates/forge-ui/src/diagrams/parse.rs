#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Supported,
    Unsupported(&'static str),
    KnownFlawed,
}

const SUPPORTED: &[&str] = &[
    "agentflow",
    "agentflow-beta",
    "architecture",
    "architecture-beta",
    "block",
    "block-beta",
    "C4Context",
    "C4Container",
    "C4Component",
    "C4Dynamic",
    "C4Deployment",
    "c4-beta",
    "classDiagram",
    "classDiagram-v2",
    "cynefin-beta",
    "erDiagram",
    "eventmodeling",
    "flowchart",
    "flowchart-v2",
    "flowchart-elk",
    "graph",
    "gantt",
    "gitGraph",
    "info",
    "ishikawa",
    "ishikawa-beta",
    "journey",
    "json",
    "json-beta",
    "yaml",
    "yaml-beta",
    "kanban",
    "mindmap",
    "packet",
    "packet-beta",
    "pie",
    "quadrantChart",
    "radar-beta",
    "railroad-beta",
    "railroad-ebnf-beta",
    "railroad-abnf-beta",
    "railroad-peg-beta",
    "requirement",
    "requirementDiagram",
    "sankey",
    "sankey-beta",
    "sequenceDiagram",
    "stateDiagram",
    "stateDiagram-v2",
    "swimlane-beta",
    "timeline",
    "treeView-beta",
    "treemap",
    "treemap-beta",
    "usecase-beta",
    "venn-beta",
    "wardley-beta",
    "xychart",
    "xychart-beta",
    "zenuml",
];

#[must_use]
pub fn classify(source: &str) -> Verdict {
    let head = source
        .lines()
        .map(str::trim_start)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let keyword = head.split_whitespace().next().unwrap_or("");
    if SUPPORTED.contains(&keyword) {
        return Verdict::Supported;
    }
    Verdict::Unsupported("无法识别图类型")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_35_FAMILY_HEADERS: [&str; 35] = [
        "agentflow",
        "architecture-beta",
        "block-beta",
        "C4Context",
        "classDiagram",
        "cynefin-beta",
        "erDiagram",
        "eventmodeling",
        "flowchart",
        "gantt",
        "gitGraph",
        "info",
        "ishikawa-beta",
        "journey",
        "json",
        "kanban",
        "mindmap",
        "packet-beta",
        "pie",
        "quadrantChart",
        "radar-beta",
        "railroad-beta",
        "requirementDiagram",
        "sankey-beta",
        "sequenceDiagram",
        "stateDiagram-v2",
        "swimlane-beta",
        "timeline",
        "treeView-beta",
        "treemap",
        "usecase-beta",
        "venn-beta",
        "wardley-beta",
        "xychart-beta",
        "zenuml",
    ];

    const FAMILY_ALIASES: &[&str] = &[
        "agentflow-beta",
        "architecture",
        "block",
        "C4Container",
        "C4Component",
        "C4Dynamic",
        "C4Deployment",
        "c4-beta",
        "classDiagram-v2",
        "flowchart-v2",
        "flowchart-elk",
        "graph",
        "ishikawa",
        "json-beta",
        "yaml",
        "yaml-beta",
        "packet",
        "railroad-ebnf-beta",
        "railroad-abnf-beta",
        "railroad-peg-beta",
        "requirement",
        "sankey",
        "stateDiagram",
        "treemap-beta",
        "xychart",
    ];

    #[test]
    fn all_35_merman_diagram_families_are_supported() {
        for header in ALL_35_FAMILY_HEADERS {
            let source = format!("{header}\n  A --> B");
            assert_eq!(
                classify(&source),
                Verdict::Supported,
                "图族关键字 {header} 应归入 Supported"
            );
        }
    }

    #[test]
    fn family_aliases_are_supported() {
        for alias in FAMILY_ALIASES {
            let source = format!("  \n{alias}\n  A --> B");
            assert_eq!(
                classify(&source),
                Verdict::Supported,
                "别名关键字 {alias} 应归入 Supported"
            );
        }
    }

    #[test]
    fn radar_beta_and_architecture_beta_are_supported() {
        assert_eq!(classify("radar-beta\naxis a, b"), Verdict::Supported);
        assert_eq!(classify("architecture-beta\n a:b"), Verdict::Supported);
    }

    #[test]
    fn unrecognized_type_is_unsupported() {
        assert_eq!(
            classify("hello world"),
            Verdict::Unsupported("无法识别图类型")
        );
        assert_eq!(classify(""), Verdict::Unsupported("无法识别图类型"));
        assert_eq!(classify("   \n\t "), Verdict::Unsupported("无法识别图类型"));
        assert_eq!(classify("flowc"), Verdict::Unsupported("无法识别图类型"));
    }
}
