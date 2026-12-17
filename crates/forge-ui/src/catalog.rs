use forge_agents::{AGENTS, EXPERTS, SKILLS};

#[derive(Debug)]
pub struct Entry {
    pub name: &'static str,
    pub description: &'static str,
}

#[must_use]
pub fn skills() -> Vec<Entry> {
    entries(SKILLS)
}

#[must_use]
pub fn experts() -> Vec<Entry> {
    entries(EXPERTS)
}

#[must_use]
pub fn agent_display_names() -> Vec<&'static str> {
    AGENTS
        .iter()
        .map(|agent| agent.definition().identity.display_name)
        .collect()
}

#[must_use]
pub fn description(source: &str) -> &str {
    frontmatter(source)
        .and_then(|body| body.lines().find(|line| line.starts_with("description:")))
        .map_or("", |line| line["description:".len()..].trim())
}

#[must_use]
pub fn matches(query: &str, name: &str, entry_description: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || name.to_lowercase().contains(&query)
        || entry_description.to_lowercase().contains(&query)
}

fn entries(list: &[(&'static str, &'static str)]) -> Vec<Entry> {
    list.iter()
        .map(|(name, source)| Entry {
            name,
            description: description(source),
        })
        .collect()
}

fn frontmatter(source: &str) -> Option<&str> {
    let body = source.strip_prefix("---\n")?;
    let delimiter = body.find("\n---")?;
    let after_delimiter = &body[delimiter + 4..];
    if after_delimiter.starts_with('\n') || after_delimiter.is_empty() {
        Some(&body[..delimiter])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_length_matches_embedded_list() {
        assert_eq!(skills().len(), SKILLS.len());
    }

    #[test]
    fn experts_length_matches_embedded_list() {
        assert_eq!(experts().len(), EXPERTS.len());
    }

    #[test]
    fn skill_entries_keep_list_order_and_names() {
        let names: Vec<&str> = skills().iter().map(|entry| entry.name).collect();
        let expected: Vec<&str> = SKILLS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, expected);
    }

    #[test]
    fn expert_entries_keep_list_order_and_names() {
        let names: Vec<&str> = experts().iter().map(|entry| entry.name).collect();
        let expected: Vec<&str> = EXPERTS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, expected);
    }

    #[test]
    fn description_is_taken_from_frontmatter() {
        let source = "---\nname: demo\ndescription:  追问到底，产出共识清单  \n---\n\n# 正文";
        assert_eq!(description(source), "追问到底，产出共识清单");
    }

    #[test]
    fn description_without_frontmatter_is_empty() {
        assert_eq!(description("# 正文\n没有 frontmatter"), "");
    }

    #[test]
    fn description_missing_field_is_empty() {
        assert_eq!(description("---\nname: demo\n---\n正文"), "");
    }

    #[test]
    fn description_unclosed_frontmatter_is_empty() {
        assert_eq!(description("---\nname: demo\n正文"), "");
    }

    #[test]
    fn description_of_every_embedded_skill_is_non_empty() {
        for entry in skills() {
            assert_ne!(entry.description, "", "技能 {} 缺描述", entry.name);
        }
    }

    #[test]
    fn description_of_every_embedded_expert_is_non_empty() {
        for entry in experts() {
            assert_ne!(entry.description, "", "专家 {} 缺描述", entry.name);
        }
    }

    #[test]
    fn empty_query_matches_everything() {
        assert!(matches("", "grilling", "任意描述"));
        assert!(matches("   ", "grilling", "任意描述"));
    }

    #[test]
    fn query_matches_name_case_insensitively() {
        assert!(matches("GRILL", "grilling", "其它"));
        assert!(matches("to-spec", "To-Spec", "其它"));
    }

    #[test]
    fn query_matches_description_case_insensitively() {
        assert!(matches("共识", "grilling", "产出共识清单"));
        assert!(matches("SPEC", "grilling", "落成 Spec 文档"));
    }

    #[test]
    fn query_matching_neither_is_rejected() {
        assert!(!matches("不存在", "grilling", "共识清单"));
    }

    #[test]
    fn display_names_walk_agent_definitions_in_order() {
        let expected: Vec<&str> = AGENTS
            .iter()
            .map(|agent| agent.definition().identity.display_name)
            .collect();
        assert_eq!(agent_display_names(), expected);
        assert_eq!(agent_display_names().len(), AGENTS.len());
    }
}
