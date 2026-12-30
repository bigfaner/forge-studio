//! 简报、处置提示词与内联收尾指引的确定性纯内存合成（design §1 brief.rs）。
//! 除历史 `resume.md` 与效度戳的只读探查外零 IO：Studio 不向磁盘写简报、处置提示词
//! 或收尾指引，动态快照（池、记录、链深）由调用方在合成瞬间取数注入。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::errors::DispatchError;

pub const GENERIC_WORKER: &str = "forge-worker";
pub const TRIAGE_ANALYST: &str = "triage-analyst";

const RESUME_FILE_NAME: &str = "resume.md";
const RESUME_VALIDITY_FILE_NAME: &str = "resume.validity.json";

const PLACEHOLDER_PREFIX: &str = "forge-dispatch:";

/// 结构化占位的派发支路（`kind=task|triage`，键序固定、以 `; ` 分隔）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchKind {
    Task,
    Triage,
}

impl DispatchKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Triage => "triage",
        }
    }
}

/// 严格解析出的结构化占位：`forge-dispatch: kind=task; slug=<slug>; local_id=<local_id>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPlaceholder {
    pub kind: DispatchKind,
    pub slug: String,
    pub local_id: String,
}

impl DispatchPlaceholder {
    #[must_use]
    pub fn placeholder(&self) -> String {
        placeholder_text(self.kind, &self.slug, &self.local_id)
    }
}

#[must_use]
pub fn placeholder_text(kind: DispatchKind, slug: &str, local_id: &str) -> String {
    format!(
        "{PLACEHOLDER_PREFIX} kind={}; slug={slug}; local_id={local_id}",
        kind.as_str()
    )
}

/// 严格模式解析：整段 prompt（去首尾空白后）必须是结构化占位本身；
/// 缺键、多键、键序不符、未知 kind、空值或值含分隔符一律拒绝。
#[must_use]
pub fn parse_dispatch_placeholder(prompt: &str) -> Option<DispatchPlaceholder> {
    let body = prompt.trim().strip_prefix(PLACEHOLDER_PREFIX)?.trim();
    let mut parts = body.split("; ").map(str::trim);
    let kind = parse_kind(parts.next()?)?;
    let slug = parse_value(parts.next()?, "slug")?;
    let local_id = parse_value(parts.next()?, "local_id")?;
    if parts.next().is_some() {
        return None;
    }
    Some(DispatchPlaceholder {
        kind,
        slug,
        local_id,
    })
}

fn parse_kind(raw: &str) -> Option<DispatchKind> {
    let value = raw.strip_prefix("kind=")?;
    match value {
        "task" => Some(DispatchKind::Task),
        "triage" => Some(DispatchKind::Triage),
        _ => None,
    }
}

fn parse_value(raw: &str, key: &str) -> Option<String> {
    let value = raw.strip_prefix(key)?.strip_prefix('=')?;
    if value.is_empty() || value.contains(';') || value.contains('=') {
        return None;
    }
    value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '/' | '_'))
        .then(|| value.to_owned())
}

/// 简报绝对路径组：`RESUME_FILE` 由 `TASK_DIR` 单点推导。
#[derive(Debug, Clone)]
pub struct BriefPaths {
    pub project_root: PathBuf,
    pub task_dir: PathBuf,
    pub spec_file: PathBuf,
    pub design_dir: PathBuf,
}

impl BriefPaths {
    #[must_use]
    pub fn resume_file(&self) -> PathBuf {
        self.task_dir.join(RESUME_FILE_NAME)
    }
}

/// `## 影响范围` 分组：项目相对路径，组内字母序、缺组整组省。
#[derive(Debug, Clone, Default)]
pub struct ScopeFiles {
    pub created: Vec<String>,
    pub modified: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerequisiteSnapshot {
    pub slug: String,
    pub local_id: String,
    pub task_status: String,
}

/// 简报合成输入：任务卡正本字段 + 领取瞬间取数的动态快照。
#[derive(Debug, Clone)]
pub struct BriefTask {
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub brief: Option<String>,
    pub acceptance_criteria: Vec<String>,
    pub scope: Option<ScopeFiles>,
    /// 附加上下文：`K=V; K=V`，键序字母序（BTreeMap 保证同输入恒同简报）。
    pub context: BTreeMap<String, String>,
    pub tiers: Vec<String>,
    pub priority: Option<String>,
    pub complexity: String,
    /// fix 链源（`slug/local` 形态；非修复卡缺席）。
    pub fix_of: Option<String>,
    pub prerequisites: Vec<PrerequisiteSnapshot>,
}

/// `<resume>` 续跑段两态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeSection {
    Fresh,
    Stale,
}

/// 续跑探查：仅当历史 `resume.md` 在场时返回其效度态（唯一的合成期 IO）。
/// 效度戳文件缺席或 `stamp` 与当前效度域不一致 → `Stale`（证据不可复用）。
#[must_use]
pub fn resume_section(paths: &BriefPaths, validity_domain: &str) -> Option<ResumeSection> {
    let resume = paths.resume_file();
    fs::metadata(&resume).ok().filter(fs::Metadata::is_file)?;
    let stamp = read_validity_stamp(&paths.task_dir.join(RESUME_VALIDITY_FILE_NAME));
    let matches = stamp.is_some_and(|stamp| stamp == validity_domain);
    Some(if matches {
        ResumeSection::Fresh
    } else {
        ResumeSection::Stale
    })
}

#[derive(Deserialize)]
struct ValidityStamp {
    stamp: String,
}

fn read_validity_stamp(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<ValidityStamp>(&raw)
        .ok()
        .map(|stamp| stamp.stamp)
}

fn quality_gate(complexity: &str) -> Result<&'static str, DispatchError> {
    match complexity {
        "low" => Ok(LOW_GATE),
        "medium" | "high" => Ok(STANDARD_GATE),
        other => Err(DispatchError::InvalidStoredValue {
            field: "complexity",
            value: other.to_owned(),
        }),
    }
}

const LOW_GATE: &str = concat!(
    "根据本次任务的改动范围，自行构造最合适的验证命令：选对目标包与命令形态——不得机械套用固定的命令配方。\n",
    "1. 改动包的类型检查——本次收窄为仅改动包，不含依赖它的包\n",
    "2. 改动文件 lint\n",
    "3. 改动包/模块的定向单元测试——本项必须完整执行",
);

const STANDARD_GATE: &str = concat!(
    "根据本次任务的改动范围，自行构造最合适的验证命令：选对目标包与命令形态——不得机械套用固定的命令配方。\n",
    "1. 受影响包的类型检查/构建，含直接依赖它的包\n",
    "2. 改动文件 lint\n",
    "3. 改动包/模块的定向单元测试（用该测试框架的原生命令）",
);

/// 任务简报全文：`# 标题` → `## 元数据` → `## 任务目标`（逐字）→ `## 验收条件`
/// （逐字判据）→ `## 影响范围`（项目相对路径，以 `PROJECT_ROOT` 定锚）→
/// `## 质量门禁`（按复杂度选）→ 可选 `<resume>` 续跑段（路径全部展开为绝对路径）。
pub fn compose_dispatch_brief(
    task: &BriefTask,
    paths: &BriefPaths,
    validity_domain: &str,
) -> Result<String, DispatchError> {
    let mut doc = format!("# {}\n\n", task.title);
    doc.push_str(&meta_block(task, paths));
    if let Some(brief) = task.brief.as_deref().filter(|b| !b.trim().is_empty()) {
        doc.push_str("## 任务目标\n\n");
        doc.push_str(brief.trim());
        doc.push_str("\n\n");
    }
    if !task.acceptance_criteria.is_empty() {
        doc.push_str("## 验收条件\n\n");
        for criterion in &task.acceptance_criteria {
            doc.push_str("- ");
            doc.push_str(&single_line(criterion));
            doc.push('\n');
        }
        doc.push('\n');
    }
    if let Some(scope) = scope_section(task.scope.as_ref()) {
        doc.push_str(&scope);
        doc.push_str("\n\n");
    }
    doc.push_str("## 质量门禁\n\n");
    doc.push_str(quality_gate(&task.complexity)?);
    doc.push('\n');
    if let Some(section) = resume_section(paths, validity_domain) {
        doc.push_str("\n\n");
        doc.push_str(&resume_block(paths, section));
    }
    Ok(doc.trim_end().to_owned())
}

fn meta_block(task: &BriefTask, paths: &BriefPaths) -> String {
    let mut lines = vec![
        "## 元数据".to_owned(),
        format!("- TASK_KEY: {}/{}", task.slug, task.local_id),
        format!("- PROJECT_ROOT: {}", display(paths.project_root.as_path())),
        format!("- TASK_DIR: {}", display(paths.task_dir.as_path())),
        format!("- RESUME_FILE: {}", display(paths.resume_file().as_path())),
        format!("- SPEC_FILE: {}", display(paths.spec_file.as_path())),
        format!("- DESIGN_DIR: {}", display(paths.design_dir.as_path())),
    ];
    if !task.tiers.is_empty() {
        lines.push(format!("- TIERS: {}", task.tiers.join("/")));
    }
    lines.push(format!("- FLAGS: {}", flags_line(task)));
    let prerequisites = prerequisites_line(&task.prerequisites);
    if let Some(prerequisites) = prerequisites {
        lines.push(format!("- PREREQUISITES: {prerequisites}"));
    }
    if !task.context.is_empty() {
        let context: Vec<String> = task
            .context
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        lines.push(format!("- CONTEXT: {}", context.join("; ")));
    }
    lines.push(String::new());
    lines.push(String::new());
    lines.join("\n")
}

fn flags_line(task: &BriefTask) -> String {
    let mut flags = Vec::new();
    if let Some(priority) = task.priority.as_deref().filter(|p| !p.is_empty()) {
        flags.push(format!("priority={priority}"));
    }
    flags.push(format!("complexity={}", task.complexity));
    if let Some(fix_of) = task.fix_of.as_deref().filter(|f| !f.is_empty()) {
        flags.push(format!("fix-of {fix_of}"));
    }
    flags.join(", ")
}

fn prerequisites_line(prerequisites: &[PrerequisiteSnapshot]) -> Option<String> {
    if prerequisites.is_empty() {
        return None;
    }
    let mut keys: Vec<(&PrerequisiteSnapshot, String)> = prerequisites
        .iter()
        .map(|prereq| (prereq, format!("{}/{}", prereq.slug, prereq.local_id)))
        .collect();
    keys.sort_by(|a, b| a.1.cmp(&b.1));
    Some(
        keys.into_iter()
            .map(|(prereq, key)| format!("{key} [{}]", prereq.task_status))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

fn scope_section(scope: Option<&ScopeFiles>) -> Option<String> {
    let scope = scope?;
    let mut lines = vec!["## 影响范围".to_owned()];
    for (paths, label) in [
        (&scope.created, "created"),
        (&scope.modified, "modified"),
        (&scope.removed, "removed"),
    ] {
        let mut sorted = paths.clone();
        sorted.sort();
        for path in sorted {
            lines.push(format!("- {label}: {path}"));
        }
    }
    if lines.len() == 1 {
        return None;
    }
    Some(lines.join("\n"))
}

fn resume_block(paths: &BriefPaths, section: ResumeSection) -> String {
    let resume_file = display(paths.resume_file().as_path());
    match section {
        ResumeSection::Fresh => format!(
            "<resume>\n\
             续跑说明：本段在场 = 本任务已有部分进度，进度文件为 {resume_file}（效度域内的进度台账——其效度戳已与本轮效度域比对一致，可复用）。\n\
             1. 首步读取该文件：内容为「已完成 / 进行中 / 待办」三项；将未完成项转入 todo_write 后继续执行，不得重做已完成部分。\n\
             2. 同目录下按编号命名的子文件夹（如 001-login-fail/）为此前各轮产物：先核对内容，再决定沿用或重跑；未核对不得覆盖。\n\
             3. 遇到阻塞性问题时覆盖写入该文件，仅保留最新状态。\n\
             4. 本段缺席 = 首次执行：从零开始，并自第一轮起按上述方式维护该文件。\n\
             </resume>"
        ),
        ResumeSection::Stale => format!(
            "<resume>\n\
             续跑说明：本任务存在历史进度文件 {resume_file}，但其效度戳与当前效度域（HEAD commit / 基线签名）比对不一致——证据已跨效度域，不得复用。\n\
             1. 该文件降级为历史记录（只叙不判）：可读以了解此前做过什么，但其「已完成」声明一律不可信，不得据此跳过任何步骤或虚报进度。\n\
             2. 同目录编号子文件夹中的证据类产物（测试输出、截图、票据）一律重跑重取；代码结论须以当前树现读为准。\n\
             3. 从零建立 todo_write 待办并全量执行；结算前覆盖写入该文件，仅保留最新状态。\n\
             </resume>"
        ),
    }
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// AC 条目单行化：换行折叠为空格（与 submit_task 判据对齐同源）。
#[must_use]
pub fn single_line(criterion: &str) -> String {
    criterion
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 处置池快照（领取瞬间取数注入）。
#[derive(Debug, Clone, Default)]
pub struct TriagePoolSnapshot {
    pub pending: u32,
    pub in_progress: u32,
    pub blocked: u32,
    pub unmet_pending: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct TriageFixChain {
    pub depth: u64,
    pub limit: u64,
    pub remaining: u64,
}

#[derive(Debug, Clone)]
pub struct TriageRecordLine {
    pub verb: String,
    pub to_status: Option<String>,
    pub note: Option<String>,
}

/// 处置提示词输入四件套 + 链深余量与两信号。bug 台账内核未交付：
/// 复发链信号与台账工具指引留空（不渲染对应节）。
#[derive(Debug, Clone)]
pub struct TriagePromptInput {
    pub task_key: String,
    pub title: String,
    pub expert_label: String,
    pub brief: Option<String>,
    pub acceptance_criteria: Vec<String>,
    pub blocked_reason: String,
    pub pool: TriagePoolSnapshot,
    pub records: Vec<TriageRecordLine>,
    pub fix_chain: Option<TriageFixChain>,
    pub no_progress: bool,
    pub last_failure: Option<String>,
}

/// 处置提示词全文（`triage-analyst` 首条 prompt，一次性决策代理的唯一输入面）。
#[must_use]
pub fn compose_triage_prompt(input: &TriagePromptInput) -> String {
    let mut lines = vec![
        "你是派发循环的异常处置分析员（问题分类器）。一个任务在执行后被阻塞，且没有携带修复任务（修复路径缺位）。".to_owned(),
        "你的职责：基于下面的材料判断处置方案。你只做决策与建议，不执行任何处置操作。".to_owned(),
        String::new(),
        "<task-context>".to_owned(),
        format!("任务: {} {}", input.task_key, input.title),
        format!("类型: {}", input.expert_label),
    ];
    if let Some(brief) = input.brief.as_deref().filter(|b| !b.trim().is_empty()) {
        lines.push(String::new());
        lines.push("任务说明:".to_owned());
        lines.push(brief.to_owned());
    }
    if !input.acceptance_criteria.is_empty() {
        lines.push(String::new());
        lines.push("验收清单:".to_owned());
        for criterion in &input.acceptance_criteria {
            lines.push(format!("- {}", single_line(criterion)));
        }
    }
    lines.push("</task-context>".to_owned());
    lines.push(String::new());
    lines.push("<blocked-reason>".to_owned());
    lines.push(input.blocked_reason.clone());
    lines.push("</blocked-reason>".to_owned());
    lines.push(String::new());
    if input.no_progress {
        lines.push("<no-progress>".to_owned());
        lines.push("本次结算没有任何进展信号（零提交、零文件改动）。请结合阻塞类型判断：范围漏列（scope-mismatch）优先选 expand-scope 补齐 scope；环境阻塞、外部依赖不可达或范围外模块/包测试失败严禁 add-fix 而直接选 escalate；仅在确属任务自身可修复缺陷时才选 add-fix，或用 split-remainder 保留结构性独立范围。".to_owned());
        lines.push("</no-progress>".to_owned());
        lines.push(String::new());
    }
    lines.push("<pool>".to_owned());
    lines.push(format!(
        "待执行 {} · 执行中 {} · 阻塞 {} · 前置未满足 {}",
        input.pool.pending, input.pool.in_progress, input.pool.blocked, input.pool.unmet_pending
    ));
    lines.push("</pool>".to_owned());
    lines.push(String::new());
    lines.push("<recent-records>".to_owned());
    if input.records.is_empty() {
        lines.push("-（无记录）".to_owned());
    } else {
        for record in input.records.iter().rev().take(20).rev() {
            lines.push(record_line(record));
        }
    }
    lines.push("</recent-records>".to_owned());
    lines.push(String::new());
    if let Some(chain) = input.fix_chain {
        lines.push("<fix-chain>".to_owned());
        lines.push(format!(
            "fix 链深: {}（上限 {}，剩余余量 {}）",
            chain.depth, chain.limit, chain.remaining
        ));
        if chain.remaining < 1 {
            lines.push("余量不足——禁止选择 add-fix（修复链已到顶，创建修复任务必被拒绝）；请改选 split-remainder 或 escalate。".to_owned());
        }
        lines.push("</fix-chain>".to_owned());
        lines.push(String::new());
    }
    if let Some(failure) = input.last_failure.as_deref().filter(|f| !f.is_empty()) {
        lines.push("<last-failure>".to_owned());
        lines.push(
            "上一次处置分析失败，宿主拒绝原因/输出摘要如下——请针对性修正，不要重复同类错误："
                .to_owned(),
        );
        lines.push(failure.to_owned());
        lines.push("决策契约重申：只允许封闭五动作枚举 add-fix / expand-scope / wait-external / escalate / split-remainder，输出唯一一行 JSON；".to_owned());
        lines.push("add-fix / split-remainder 必带 acceptance_criteria（非空验收判据字符串数组——缺省/空数组/空白条目即无效）；expand-scope 必带 scope_add（created/modified/removed 至少含一条合法相对路径）。".to_owned());
        lines.push("</last-failure>".to_owned());
        lines.push(String::new());
    }
    lines.extend(DECISION_RULES.iter().map(|rule| (*rule).to_owned()));
    lines.join("\n")
}

fn record_line(record: &TriageRecordLine) -> String {
    let to = record.to_status.as_deref().unwrap_or("?").to_owned();
    let note = record
        .note
        .as_deref()
        .unwrap_or("")
        .replace(['\r', '\n'], " ");
    let note = note.trim();
    format!(
        "- [{}] → {to}{}",
        record.verb,
        if note.is_empty() {
            String::new()
        } else {
            format!(" — {note}")
        }
    )
}

const DECISION_RULES: [&str; 27] = [
    "决策规则（五选一，封闭枚举，无第六种）：",
    r#"1. "add-fix" —— 阻塞可由一个修复任务解决（脚本修正、配置修补、本任务范围内测试修复等）。提供："#,
    "   title（修复任务标题）、brief（必填，修复说明）、",
    "   acceptance_criteria（必填非空，验收判据字符串数组——缺省/空数组/空白条目即无效决策，建卡门拒绝）、",
    "   expert（可选，专家覆盖）、tiers（可选，交付档位覆盖）。",
    r#"2. "expand-scope" —— 阻塞为范围漏列（scope-mismatch，仅缺少数被波及文件路径即可继续原任务）。提供："#,
    "   scope_add（必填，JSON 对象含 created / modified / removed 字符串数组，三者合计至少一条合法项目相对路径，且不得与源任务既有 scope 跨组冲突）。",
    r#"3. "wait-external" —— 阻塞原因在其它任务源（另一个容器的工作需先落地，此刻建修复任务无意义）。提供：external_container（外部容器 slug）。"#,
    r#"4. "escalate" —— 上浮主会话处置（任务自身矛盾或无法自动处置、环境阻塞、范围外失败、自判高危不盲试）。提供：escalation_note（必填，包含问题归类、建议处置与理由、建议委派目标、证据指针——bug_id 或路径，不搬运全文）。"#,
    r#"5. "split-remainder" —— 剩余范围是结构性独立范围（已完成部分应保留、不应重跑整个任务）。提供：title（继任任务标题）、brief（必填，剩余范围说明）、acceptance_criteria（必填非空）、expert（可选）、tiers（可选）。"#,
    "   分界指引：scope-mismatch（仅缺漏少数被波及文件）优先选 expand-scope（原任务扩域恢复后继续）；",
    "   窄因可解整个源任务（修好即可继续原范围）→ 选 add-fix（源任务恢复后续跑）；",
    "   剩余是结构性独立范围（已完成部分有价值且不应重做）→ 选 split-remainder。",
    "",
    "硬刹车规则：遇到环境阻塞（缺工具、权限/网络/外部服务不可达、环境变量或运行时缺失）或范围外模块/包测试失败时，严禁选择 add-fix，必须直接选 escalate。",
    "防盲试条款：你自判为可形式化形态（状态机无不变式、并发竞态/时序、修复只堵单点必复发类）时主动 escalate，",
    "不要用 add-fix 盲试——盲试的单点修复是家族复发链的成因本身。",
    "",
    "输出契约（严格）：分析结束后，输出唯一一行 JSON（不带代码围栏、其后不得有任何文字），字段名与 submit_triage 的 decision 对齐：",
    r#"{"action":"add-fix","title":"...","brief":"...","acceptance_criteria":["判据 1","判据 2"]}"#,
    r#"{"action":"expand-scope","scope_add":{"created":[],"modified":["..."],"removed":[]}}"#,
    r#"{"action":"wait-external","external_container":"..."}"#,
    r#"{"action":"escalate","escalation_note":"问题归类：...；建议处置：...；建议委派：...；证据指针：..."}"#,
    r#"{"action":"split-remainder","title":"...","brief":"...","acceptance_criteria":["判据 1","判据 2"]}"#,
    "",
    "缺陷台账：可使用只读工具 list_bugs / get_bug 排查同族复发链与历史缺陷背景，在报告正文给出 bug_id 指针。",
    "提示：你只做分析与决策输出，不直接调用 submit_triage；由主会话汇总你的报告与 JSON 后提交。",
];

/// `no_claimable_tasks` 回执的内联收尾指引三步（交叉评审 → 返工重跑 → 复盘与收尾）。
/// 待复核清单行与「下一步」行由回执渲染层拼装。
#[must_use]
pub fn closing_guide_lines(slug: &str, review_pending: &[String]) -> Vec<String> {
    let listed = if review_pending.is_empty() {
        "无".to_owned()
    } else {
        review_pending.join("、")
    };
    vec![
        format!(
            "  1. 交叉评审：并行派发 architect、code-reviewer 与 ac-auditor 三个子代理交叉评审本容器交付，并对照真实代码与测试证据逐张核对已完成且带判据的任务（{listed}），调用 review_task_ac(slug=\"{slug}\", local_id=\"<id>\", results=[...])"
        ),
        format!(
            "  2. 返工重跑：若评审发现阻断问题或任意任务复核未达成，内核会自动把对应任务转已中断并派生修复卡——此时再调用 claim_task(slug=\"{slug}\") 重开运行、重新绑定本会话并派发修复卡"
        ),
        format!(
            "  3. 复盘与收尾：待全部任务复核通过且无待修卡后，结合三方评审意见与执行过程做一次复盘（提炼可沉淀为 lint/脚本/技能的改进项），再调用 record_impl_checkpoint(slug=\"{slug}\", mark=\"retro-done\") 落库四项飞轮指标并推进编排链与规格目标"
        ),
    ]
}
