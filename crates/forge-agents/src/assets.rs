//! 内嵌资产单源：正本物理文件在仓库根 assets/，经 `include_str!` 编译进本 crate，
//! 供本 crate 与下游（forge-cli 安装路径）共同引用，清单只在此定义一次。

pub const TENETS: &str = include_str!("../../../assets/prompts/tenets.md");
pub(crate) const PI_EXTENSION: &str = include_str!("../../../assets/hooks/pi-forge.ts");
pub(crate) const OPENCODE_PLUGIN: &str = include_str!("../../../assets/hooks/opencode-forge.ts");

/// (技能名, 正本)；安装落到 agent 应用的 `skills/<技能名>/SKILL.md`。
pub const SKILLS: &[(&str, &str)] = &[
    (
        "grilling",
        include_str!("../../../assets/skills/grilling/SKILL.md"),
    ),
    (
        "to-spec",
        include_str!("../../../assets/skills/to-spec/SKILL.md"),
    ),
    (
        "to-design",
        include_str!("../../../assets/skills/to-design/SKILL.md"),
    ),
    (
        "to-tasks",
        include_str!("../../../assets/skills/to-tasks/SKILL.md"),
    ),
    (
        "run-tasks",
        include_str!("../../../assets/skills/run-tasks/SKILL.md"),
    ),
    (
        "submit-task",
        include_str!("../../../assets/skills/submit-task/SKILL.md"),
    ),
    (
        "fix-bug",
        include_str!("../../../assets/skills/fix-bug/SKILL.md"),
    ),
];

/// (文件名, 正本)；正本经 `include_str!` 编译内嵌。
pub const EXPERTS: &[(&str, &str)] = &[
    (
        "architect",
        include_str!("../../../assets/experts/architect.md"),
    ),
    (
        "design-reviewer",
        include_str!("../../../assets/experts/design-reviewer.md"),
    ),
    (
        "code-reviewer",
        include_str!("../../../assets/experts/code-reviewer.md"),
    ),
    (
        "formal-verifier",
        include_str!("../../../assets/experts/formal-verifier.md"),
    ),
    (
        "ui-designer",
        include_str!("../../../assets/experts/ui-designer.md"),
    ),
    (
        "test-master",
        include_str!("../../../assets/experts/test-master.md"),
    ),
    (
        "security-auditor",
        include_str!("../../../assets/experts/security-auditor.md"),
    ),
    (
        "task-reviewer",
        include_str!("../../../assets/experts/task-reviewer.md"),
    ),
    (
        "ac-auditor",
        include_str!("../../../assets/experts/ac-auditor.md"),
    ),
    (
        "feature-builder",
        include_str!("../../../assets/experts/feature-builder.md"),
    ),
    (
        "refactor-surgeon",
        include_str!("../../../assets/experts/refactor-surgeon.md"),
    ),
    (
        "ui-craftsman",
        include_str!("../../../assets/experts/ui-craftsman.md"),
    ),
    (
        "tech-writer",
        include_str!("../../../assets/experts/tech-writer.md"),
    ),
    (
        "test-runner",
        include_str!("../../../assets/experts/test-runner.md"),
    ),
    (
        "test-script-author",
        include_str!("../../../assets/experts/test-script-author.md"),
    ),
    (
        "test-contract-author",
        include_str!("../../../assets/experts/test-contract-author.md"),
    ),
    (
        "test-journey-author",
        include_str!("../../../assets/experts/test-journey-author.md"),
    ),
    (
        "triage-analyst",
        include_str!("../../../assets/experts/triage-analyst.md"),
    ),
    (
        "forge-worker",
        include_str!("../../../assets/experts/forge-worker.md"),
    ),
    (
        "bug-hunter",
        include_str!("../../../assets/experts/bug-hunter.md"),
    ),
];

pub const CODEX_BUILTIN_TABLE: &str = include_str!("../../../assets/agent-builtin/codex.toml");
pub const AGY_BUILTIN_TABLE: &str = include_str!("../../../assets/agent-builtin/agy.toml");
pub const OPENCODE_BUILTIN_TABLE: &str =
    include_str!("../../../assets/agent-builtin/opencode.toml");
