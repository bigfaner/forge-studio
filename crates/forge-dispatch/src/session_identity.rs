// forge-domain-session-prefix-table：全仓唯一的执行器会话前缀表（规则 c 按路径豁免：forge-agent-single-source-prefix-literal）

/// 会话前缀对应的执行器清单。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Executor {
    ClaudeCode,
    Agy,
    Codex,
}

impl Executor {
    const PREFIXES: [(&str, Executor); 3] = [
        ("claude-code:", Executor::ClaudeCode),
        ("agy:", Executor::Agy),
        ("codex:", Executor::Codex),
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Executor::ClaudeCode => "claude-code",
            Executor::Agy => "agy",
            Executor::Codex => "codex",
        }
    }

    #[must_use]
    pub fn prefix(self) -> &'static str {
        match self {
            Executor::ClaudeCode => "claude-code:",
            Executor::Agy => "agy:",
            Executor::Codex => "codex:",
        }
    }

    #[must_use]
    pub fn of_prefix(session_id: &str) -> Option<Executor> {
        Self::PREFIXES
            .iter()
            .find(|(prefix, _)| session_id.starts_with(prefix))
            .map(|(_, executor)| *executor)
    }
}

/// 严格反查：未匹配已知执行器前缀返回 `None`。
#[must_use]
pub fn executor_of(session_id: &str) -> Option<Executor> {
    Executor::of_prefix(session_id)
}

/// 永不失败的宽松标签：匹配返回执行器名，未匹配返回冒号前段（与原 `runs::agent_of` 逐字一致）。
#[must_use]
pub fn executor_label(session_id: &str) -> &str {
    match Executor::of_prefix(session_id) {
        Some(executor) => executor.name(),
        None => colon_prefix(session_id),
    }
}

#[must_use]
fn colon_prefix(session_id: &str) -> &str {
    session_id.split(':').next().unwrap_or(session_id)
}

/// 拼规范会话号：`qualify(Executor::Agy, "conv-1")` → `"agy:conv-1"`。
#[must_use]
pub fn qualify(executor: Executor, raw: &str) -> String {
    let mut qualified = String::with_capacity(executor.prefix().len() + raw.len());
    qualified.push_str(executor.prefix());
    qualified.push_str(raw);
    qualified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executor_of_resolves_each_known_prefix() {
        assert_eq!(executor_of("claude-code:s1"), Some(Executor::ClaudeCode));
        assert_eq!(executor_of("agy:conv-1"), Some(Executor::Agy));
        assert_eq!(executor_of("codex:s2"), Some(Executor::Codex));
    }

    #[test]
    fn executor_of_rejects_unknown_sessions() {
        assert_eq!(executor_of("other:1"), None);
        assert_eq!(executor_of("no-colon"), None);
        assert_eq!(executor_of(""), None);
    }

    #[test]
    fn executor_label_falls_back_to_colon_prefix() {
        assert_eq!(executor_label("claude-code:s1"), "claude-code");
        assert_eq!(executor_label("agy:conv-1"), "agy");
        assert_eq!(executor_label("codex:s2"), "codex");
        assert_eq!(executor_label("other:1"), "other");
        assert_eq!(executor_label("no-colon"), "no-colon");
        assert_eq!(executor_label(""), "");
    }

    #[test]
    fn qualify_joins_executor_prefix_and_raw_session() {
        assert_eq!(qualify(Executor::ClaudeCode, "s1"), "claude-code:s1");
        assert_eq!(qualify(Executor::Agy, "conv-1"), "agy:conv-1");
        assert_eq!(qualify(Executor::Codex, "s2"), "codex:s2");
        assert_eq!(qualify(Executor::Agy, ""), "agy:");
    }

    #[test]
    fn qualify_then_executor_of_round_trips() {
        for executor in [Executor::ClaudeCode, Executor::Agy, Executor::Codex] {
            let qualified = qualify(executor, "sess");
            assert_eq!(executor_of(&qualified), Some(executor));
            assert_eq!(executor_label(&qualified), executor.name());
        }
    }

    #[test]
    fn prefixes_are_unique() {
        let prefixes: Vec<&str> = Executor::PREFIXES.iter().map(|(p, _)| *p).collect();
        for (i, a) in prefixes.iter().enumerate() {
            for b in &prefixes[i + 1..] {
                assert_ne!(a, b, "duplicate prefix");
            }
        }
    }
}
