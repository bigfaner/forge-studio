#[derive(Debug)]
pub struct Crumb {
    pub label: String,
    pub clickable: bool,
    /// slug / 文件名级：等宽 12px（ui-usage §2.3 `.crumb-mono`）。
    pub mono: bool,
}

#[derive(Debug)]
pub enum CrumbNode {
    Overview,
    Roadmap {
        slug: String,
    },
    Milestone {
        label: String,
    },
    Ledger,
    Spec {
        slug: String,
        standalone: bool,
    },
    Doc {
        file_name: String,
    },
    /// 顶级导航页（Hooks / MCP / 知识库等）：面包屑只显页名，不残留上层路径。
    TopNav {
        label: String,
    },
}

#[must_use]
pub fn crumbs(stack: &[CrumbNode]) -> Vec<Crumb> {
    stack
        .iter()
        .enumerate()
        .map(|(index, node)| Crumb {
            label: label_of(node),
            clickable: index + 1 < stack.len(),
            mono: mono_of(node),
        })
        .collect()
}

fn label_of(node: &CrumbNode) -> String {
    match node {
        CrumbNode::Overview => "概览".to_string(),
        CrumbNode::Roadmap { slug } => slug.clone(),
        CrumbNode::Ledger => "Bug 台账".to_string(),
        CrumbNode::Spec { slug, standalone } => {
            if *standalone {
                "独立 Spec".to_string()
            } else {
                slug.clone()
            }
        }
        CrumbNode::Doc { file_name } => file_name.clone(),
        CrumbNode::Milestone { label } | CrumbNode::TopNav { label } => label.clone(),
    }
}

fn mono_of(node: &CrumbNode) -> bool {
    match node {
        CrumbNode::Roadmap { .. } | CrumbNode::Doc { .. } => true,
        CrumbNode::Spec { standalone, .. } => !*standalone,
        CrumbNode::Overview
        | CrumbNode::Milestone { .. }
        | CrumbNode::Ledger
        | CrumbNode::TopNav { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{CrumbNode, crumbs};

    fn labels(stack: &[CrumbNode]) -> Vec<String> {
        crumbs(stack).into_iter().map(|c| c.label).collect()
    }

    fn clickables(stack: &[CrumbNode]) -> Vec<bool> {
        crumbs(stack).into_iter().map(|c| c.clickable).collect()
    }

    #[test]
    fn overview_only_stack() {
        assert_eq!(labels(&[CrumbNode::Overview]), vec!["概览"]);
        assert_eq!(clickables(&[CrumbNode::Overview]), vec![false]);
    }

    #[test]
    fn roadmap_then_milestone_uses_slug_and_title() {
        let stack = vec![
            CrumbNode::Overview,
            CrumbNode::Roadmap { slug: "r1".into() },
            CrumbNode::Milestone {
                label: "M1 交付".into(),
            },
        ];
        assert_eq!(labels(&stack), vec!["概览", "r1", "M1 交付"]);
        assert_eq!(clickables(&stack), vec![true, true, false]);
    }

    #[test]
    fn standalone_spec_shows_standalone_label() {
        let stack = vec![
            CrumbNode::Overview,
            CrumbNode::Spec {
                slug: "orphan".into(),
                standalone: true,
            },
        ];
        assert_eq!(labels(&stack), vec!["概览", "独立 Spec"]);
    }

    #[test]
    fn attached_spec_shows_slug() {
        let stack = vec![
            CrumbNode::Overview,
            CrumbNode::Roadmap { slug: "r1".into() },
            CrumbNode::Spec {
                slug: "spec-a".into(),
                standalone: false,
            },
        ];
        assert_eq!(labels(&stack), vec!["概览", "r1", "spec-a"]);
    }

    #[test]
    fn doc_appends_file_name_at_tail() {
        let stack = vec![
            CrumbNode::Overview,
            CrumbNode::Spec {
                slug: "spec-a".into(),
                standalone: false,
            },
            CrumbNode::Doc {
                file_name: "design.md".into(),
            },
        ];
        assert_eq!(labels(&stack), vec!["概览", "spec-a", "design.md"]);
        assert_eq!(clickables(&stack), vec![true, true, false]);
    }

    #[test]
    fn ledger_shows_bug_ledger_label() {
        let stack = vec![CrumbNode::Overview, CrumbNode::Ledger];
        assert_eq!(labels(&stack), vec!["概览", "Bug 台账"]);
        assert_eq!(clickables(&stack), vec![true, false]);
    }

    #[test]
    fn mono_marks_slug_and_file_name_levels() {
        let stack = vec![
            CrumbNode::Overview,
            CrumbNode::Roadmap { slug: "r1".into() },
            CrumbNode::Milestone {
                label: "M1 交付".into(),
            },
            CrumbNode::Spec {
                slug: "spec-a".into(),
                standalone: false,
            },
            CrumbNode::Doc {
                file_name: "design.md".into(),
            },
            CrumbNode::Ledger,
        ];
        let items = crumbs(&stack);
        let mono: Vec<bool> = items.iter().map(|c| c.mono).collect();
        assert_eq!(
            mono,
            vec![false, true, false, true, true, false],
            "等宽级 = Roadmap slug / Spec slug / 文件名；独立 Spec 显示名称，非等宽"
        );
        let standalone = crumbs(&[CrumbNode::Spec {
            slug: "orphan".into(),
            standalone: true,
        }]);
        assert!(!standalone[0].mono);
    }

    #[test]
    fn top_nav_shows_page_name_only() {
        let items = crumbs(&[
            CrumbNode::Overview,
            CrumbNode::TopNav {
                label: "Hooks".into(),
            },
        ]);
        assert_eq!(
            items.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            vec!["概览", "Hooks"]
        );
        assert_eq!(
            items.iter().map(|c| c.mono).collect::<Vec<_>>(),
            vec![false, false],
            "顶级页名非等宽级"
        );
    }

    #[test]
    fn empty_stack_yields_empty_sequence() {
        assert!(crumbs(&[]).is_empty());
    }
}
