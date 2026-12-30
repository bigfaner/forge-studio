//! 目标 1/9 function 切片：简报、处置提示词与内联收尾指引的纯内存合成，
//! 结构化占位严格解析，零生成文件与续跑段两态。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use forge_dispatch::brief::{
    self, BriefPaths, BriefTask, DispatchKind, ScopeFiles, TriageFixChain, TriagePoolSnapshot,
    TriagePromptInput, TriageRecordLine, closing_guide_lines, compose_dispatch_brief,
    compose_triage_prompt, parse_dispatch_placeholder, placeholder_text, resume_section,
};

fn paths(root: &Path) -> BriefPaths {
    BriefPaths {
        project_root: root.join("project"),
        task_dir: root.join("task-dir"),
        spec_file: root
            .join("project")
            .join(".forge")
            .join("specs")
            .join("spec-slug")
            .join("spec.md"),
        design_dir: root
            .join("project")
            .join(".forge")
            .join("specs")
            .join("spec-slug")
            .join("design"),
    }
}

fn task() -> BriefTask {
    let mut context = BTreeMap::new();
    context.insert("DOMAIN".to_owned(), "forge-studio".to_owned());
    BriefTask {
        slug: "spec-slug".to_owned(),
        local_id: "1.2".to_owned(),
        title: "实现某核心逻辑".to_owned(),
        brief: Some("在核心 crate 中实现 v1 迁移并通过计划验证。".to_owned()),
        acceptance_criteria: vec![
            "只新增一张只追加表（带索引与触发器）。〔internal-api〕".to_owned(),
            "多行判据\n折成一行。〔function〕".to_owned(),
        ],
        scope: Some(ScopeFiles {
            created: vec![
                "crates/b/src/lib.rs".to_owned(),
                "crates/a/src/lib.rs".to_owned(),
            ],
            modified: vec!["crates/c/src/db.rs".to_owned()],
            removed: vec![],
        }),
        context,
        tiers: vec!["internal-api".to_owned()],
        priority: Some("P0".to_owned()),
        complexity: "medium".to_owned(),
        fix_of: None,
        prerequisites: vec![brief::PrerequisiteSnapshot {
            slug: "spec-slug".to_owned(),
            local_id: "1.1".to_owned(),
            task_status: "completed".to_owned(),
        }],
    }
}

#[test]
fn brief_is_deterministic_and_carries_verbatim_goal_criteria_scope_context_and_paths() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    let first = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");
    let second = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");
    assert_eq!(first, second, "同一任务同一尝试渲染一致");

    assert!(
        first.starts_with("# 实现某核心逻辑\n\n## 元数据\n"),
        "{first}"
    );
    for line in [
        "- TASK_KEY: spec-slug/1.2",
        "- PROJECT_ROOT: ",
        "- TASK_DIR: ",
        "- RESUME_FILE: ",
        "- SPEC_FILE: ",
        "- DESIGN_DIR: ",
        "- TIERS: internal-api",
        "- FLAGS: priority=P0, complexity=medium",
        "- PREREQUISITES: spec-slug/1.1 [completed]",
        "- CONTEXT: DOMAIN=forge-studio",
        "## 任务目标",
        "在核心 crate 中实现 v1 迁移并通过计划验证。",
        "## 验收条件",
        "- 只新增一张只追加表（带索引与触发器）。〔internal-api〕",
        "- 多行判据 折成一行。〔function〕",
        "## 影响范围",
        "- created: crates/a/src/lib.rs",
        "- created: crates/b/src/lib.rs",
        "- modified: crates/c/src/db.rs",
    ] {
        assert!(first.contains(line), "简报缺「{line}」：\n{first}");
    }
    assert!(first.contains("## 质量门禁"));
    assert!(
        first.contains("1. 受影响包的类型检查/构建，含直接依赖它的包"),
        "中高档共用一式门禁：{first}"
    );
    let design_dir = paths.design_dir.to_string_lossy().into_owned();
    assert!(
        first.contains(&design_dir),
        "设计目录展开为绝对路径：{first}"
    );
}

#[test]
fn brief_selects_the_low_gate_for_low_complexity_and_the_shared_gate_otherwise() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    for (complexity, expected) in [
        (
            "low",
            "1. 改动包的类型检查——本次收窄为仅改动包，不含依赖它的包",
        ),
        ("medium", "1. 受影响包的类型检查/构建，含直接依赖它的包"),
        ("high", "1. 受影响包的类型检查/构建，含直接依赖它的包"),
    ] {
        let mut input = task();
        input.complexity = complexity.to_owned();
        let doc = compose_dispatch_brief(&input, &paths, "v").expect("brief");
        assert!(doc.contains(expected), "complexity={complexity}：{doc}");
    }
    let mut unknown = task();
    unknown.complexity = "extreme".to_owned();
    let error = compose_dispatch_brief(&unknown, &paths, "v").expect_err("未知复杂度应拒绝");
    assert!(error.to_string().contains("complexity"), "{error}");
}

#[test]
fn brief_marks_fix_of_and_omits_absent_optional_lines() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    let mut input = task();
    input.fix_of = Some("spec-slug/1.1".to_owned());
    input.scope = None;
    input.context = BTreeMap::new();
    input.prerequisites = Vec::new();
    input.tiers = Vec::new();
    input.priority = None;
    let doc = compose_dispatch_brief(&input, &paths, "v").expect("brief");
    assert!(
        doc.contains("- FLAGS: complexity=medium, fix-of spec-slug/1.1"),
        "{doc}"
    );
    for absent in [
        "- TIERS: ",
        "- PREREQUISITES: ",
        "- CONTEXT: ",
        "## 影响范围",
    ] {
        assert!(!doc.contains(absent), "缺省行/段应整行整段省略：{doc}");
    }
}

#[test]
fn brief_without_resume_file_has_no_resume_section_and_writes_nothing_to_task_dir() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    fs::create_dir_all(&paths.task_dir).expect("task dir");
    let before = fs::read_dir(&paths.task_dir).expect("listing").count();

    let doc = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");

    assert!(!doc.contains("<resume>"), "无历史进度时零续跑段：{doc}");
    let after = fs::read_dir(&paths.task_dir).expect("listing").count();
    assert_eq!(before, after, "合成不得向任务目录写任何文件");
}

#[test]
fn resume_section_is_reusable_when_the_validity_stamp_matches() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    fs::create_dir_all(&paths.task_dir).expect("task dir");
    fs::write(paths.resume_file(), "# 已完成\n- 前半").expect("resume");
    fs::write(
        paths.task_dir.join("resume.validity.json"),
        r#"{"stamp":"validity"}"#,
    )
    .expect("stamp");

    let doc = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");

    assert!(doc.contains("<resume>"), "{doc}");
    let resume_file = paths.resume_file().to_string_lossy().into_owned();
    assert!(
        doc.contains(&format!("进度文件为 {resume_file}（效度域内的进度台账")),
        "可复用续跑段展开 RESUME_FILE 绝对路径：{doc}"
    );
    assert!(!doc.contains("不得复用"), "{doc}");
    assert_eq!(
        resume_section(&paths, "validity"),
        Some(brief::ResumeSection::Fresh)
    );
}

#[test]
fn resume_section_degrades_to_stale_when_the_stamp_drifts_or_is_missing() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    fs::create_dir_all(&paths.task_dir).expect("task dir");
    fs::write(paths.resume_file(), "# 已完成").expect("resume");

    let doc = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");
    assert!(
        doc.contains("证据已跨效度域，不得复用"),
        "效度戳缺失按不可复用降级：{doc}"
    );
    assert!(doc.contains("其「已完成」声明一律不可信"), "{doc}");
    assert_eq!(
        resume_section(&paths, "validity"),
        Some(brief::ResumeSection::Stale)
    );

    fs::write(
        paths.task_dir.join("resume.validity.json"),
        r#"{"stamp":"other-domain"}"#,
    )
    .expect("stamp");
    let doc = compose_dispatch_brief(&task(), &paths, "validity").expect("brief");
    assert!(doc.contains("不得复用"), "效度域漂移按不可复用降级：{doc}");
}

#[test]
fn brief_carries_no_constant_core_discipline_and_no_unexpanded_placeholders() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    fs::create_dir_all(&paths.task_dir).expect("task dir");
    fs::write(paths.resume_file(), "progress").expect("resume");
    let doc = compose_dispatch_brief(&task(), &paths, "v").expect("brief");
    for banned in [
        "## 核心纪律",
        "{task_loop.",
        "{issue-key}",
        "{{",
        "todo_write 待办清单",
    ] {
        assert!(!doc.contains(banned), "简报不得含「{banned}」：{doc}");
    }
    assert!(
        !doc.contains("回合结束前必须调用 submit_task"),
        "简报不含恒定核心纪律：{doc}"
    );
}

#[test]
fn triage_prompt_carries_context_reason_pool_records_chain_and_output_contract() {
    let prompt = compose_triage_prompt(&TriagePromptInput {
        task_key: "spec-slug/1.3".to_owned(),
        title: "受阻任务".to_owned(),
        expert_label: "feature-builder".to_owned(),
        brief: Some("受阻任务的简报正文".to_owned()),
        acceptance_criteria: vec!["判据 A".to_owned()],
        blocked_reason: "cargo gate 报缺白名单登记".to_owned(),
        pool: TriagePoolSnapshot {
            pending: 2,
            in_progress: 0,
            blocked: 1,
            unmet_pending: 1,
        },
        records: vec![
            TriageRecordLine {
                verb: "claim".to_owned(),
                to_status: Some("in_progress".to_owned()),
                note: None,
            },
            TriageRecordLine {
                verb: "submit".to_owned(),
                to_status: Some("blocked".to_owned()),
                note: Some("失败\n摘要".to_owned()),
            },
        ],
        fix_chain: Some(TriageFixChain {
            depth: 2,
            limit: 7,
            remaining: 5,
        }),
        no_progress: false,
        last_failure: None,
    });

    for section in [
        "<task-context>",
        "任务: spec-slug/1.3 受阻任务",
        "类型: feature-builder",
        "受阻任务的简报正文",
        "- 判据 A",
        "<blocked-reason>",
        "cargo gate 报缺白名单登记",
        "<pool>",
        "待执行 2 · 执行中 0 · 阻塞 1 · 前置未满足 1",
        "<recent-records>",
        "- [submit] → blocked — 失败 摘要",
        "<fix-chain>",
        "fix 链深: 2（上限 7，剩余余量 5）",
        "决策规则（五选一，封闭枚举，无第六种）：",
        "\"expand-scope\"",
        "\"scope_add\"",
        "\"wait-external\"",
        "输出契约（严格）",
        "{\"action\":\"expand-scope\",\"scope_add\":{\"created\":[],\"modified\":[\"...\"],\"removed\":[]}}",
        "\"acceptance_criteria\"",
        "\"external_container\"",
        "\"escalation_note\"",
        "scope-mismatch（仅缺漏少数被波及文件）优先选 expand-scope",
        "硬刹车规则：遇到环境阻塞",
        "范围外模块/包测试失败时，严禁选择 add-fix，必须直接选 escalate。",
        "list_bugs / get_bug",
    ] {
        assert!(
            prompt.contains(section),
            "处置提示词缺「{section}」：\n{prompt}"
        );
    }
    assert!(
        !prompt.contains("<signals>") && !prompt.contains("<ledger-tools>"),
        "复发链信号节仍留空：{prompt}"
    );
    assert!(
        !prompt.contains("getBug") && !prompt.contains("listBugs"),
        "不应残留旧驼峰台账工具名：{prompt}"
    );
}

#[test]
fn triage_prompt_renders_no_progress_last_failure_and_chain_exhaustion_guards() {
    let prompt = compose_triage_prompt(&TriagePromptInput {
        task_key: "spec-slug/1.3".to_owned(),
        title: "受阻任务".to_owned(),
        expert_label: "gate".to_owned(),
        brief: None,
        acceptance_criteria: Vec::new(),
        blocked_reason: "零进展".to_owned(),
        pool: TriagePoolSnapshot::default(),
        records: Vec::new(),
        fix_chain: Some(TriageFixChain {
            depth: 7,
            limit: 7,
            remaining: 0,
        }),
        no_progress: true,
        last_failure: Some("上次报告不合格".to_owned()),
    });

    assert!(prompt.contains("<no-progress>"), "{prompt}");
    assert!(
        !prompt.contains("优先评估能否用 add-fix 修复阻塞根因"),
        "应移除旧的零改动优先 add-fix 措辞：{prompt}"
    );
    assert!(
        prompt.contains("scope-mismatch")
            && prompt.contains("expand-scope")
            && prompt.contains("范围外模块/包测试失败严禁 add-fix 而直接选 escalate"),
        "no-progress 应按阻塞类型分流并带硬刹车：{prompt}"
    );
    assert!(prompt.contains("<last-failure>"), "{prompt}");
    assert!(
        prompt.contains(
            "封闭五动作枚举 add-fix / expand-scope / wait-external / escalate / split-remainder"
        ) && prompt.contains("expand-scope 必带 scope_add"),
        "last-failure 应重申五动作与 scope_add：{prompt}"
    );
    assert!(prompt.contains("上次报告不合格"), "{prompt}");
    assert!(prompt.contains("余量不足——禁止选择 add-fix"), "{prompt}");
    assert!(prompt.contains("-（无记录）"), "{prompt}");
    assert!(!prompt.contains("任务说明:"), "缺简报整节省略：{prompt}");
}

#[test]
fn closing_guide_names_the_three_steps_with_the_pending_review_list() {
    let lines = closing_guide_lines("spec-slug", &["1.1".to_owned(), "1.2".to_owned()]);
    let guide = lines.join("\n");
    assert!(guide.contains("1. 交叉评审："), "{guide}");
    assert!(
        guide.contains("派发 architect、code-reviewer 与 ac-auditor"),
        "{guide}"
    );
    assert!(
        !guide.contains("architect-reviewer") && !guide.contains("design-reviewer"),
        "{guide}"
    );
    assert!(guide.contains("ac-auditor"), "{guide}");
    assert!(guide.contains("复盘"), "{guide}");
    assert!(guide.contains("（1.1、1.2）"), "{guide}");
    assert!(guide.contains("claim_task(slug=\"spec-slug\")"), "{guide}");
    assert!(
        guide.contains("record_impl_checkpoint(slug=\"spec-slug\", mark=\"retro-done\")"),
        "{guide}"
    );

    let empty = closing_guide_lines("spec-slug", &[]).join("\n");
    assert!(empty.contains("（无）"), "{empty}");
}

#[test]
fn structural_placeholders_round_trip_and_strict_rejects_deviations() {
    let text = placeholder_text(DispatchKind::Task, "spec-slug", "1.2");
    assert_eq!(
        text,
        "forge-dispatch: kind=task; slug=spec-slug; local_id=1.2"
    );
    let parsed = parse_dispatch_placeholder(&text).expect("正例应通过");
    assert_eq!(parsed.kind, DispatchKind::Task);
    assert_eq!(parsed.slug, "spec-slug");
    assert_eq!(parsed.local_id, "1.2");
    assert_eq!(parsed.placeholder(), text);
    assert_eq!(
        parse_dispatch_placeholder(&format!("  {text}\n")),
        Some(parsed),
        "首尾空白容忍"
    );
    assert_eq!(
        parse_dispatch_placeholder(&placeholder_text(
            DispatchKind::Triage,
            "spec-slug",
            "fix-1"
        ))
        .expect("triage 正例")
        .kind,
        DispatchKind::Triage
    );

    for rejected in [
        "forge-dispatch: kind=explore; slug=a; local_id=1",
        "forge-dispatch: kind=task; slug=a",
        "forge-dispatch: kind=task; slug=a; local_id=",
        "forge-dispatch: kind=task; slug=a; local_id=1; extra=2",
        "forge-dispatch: slug=a; kind=task; local_id=1",
        "forge-dispatch: kind=task;local_id=1;slug=a",
        "forge-dispatch: kind=task; slug=; local_id=1",
        "forge-dispatch: kind=task; slug=a; local_id=1；尾随中文分号",
        "请派发 forge-dispatch: kind=task; slug=a; local_id=1",
        "forge-dispatch: kind=task; slug=a=b; local_id=1",
        "自然的派发请求，请处理 spec-slug/1.2",
        "",
    ] {
        assert!(
            parse_dispatch_placeholder(rejected).is_none(),
            "应拒绝：{rejected}"
        );
    }
}

#[test]
fn meta_paths_stay_absolute() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = paths(root.path());
    let doc = compose_dispatch_brief(&task(), &paths, "v").expect("brief");
    for line in doc.lines().filter(|l| l.starts_with("- PROJECT_ROOT")) {
        assert!(
            Path::new(line.trim_start_matches("- PROJECT_ROOT: ")).is_absolute(),
            "PROJECT_ROOT 须绝对路径：{line}"
        );
    }
}

#[test]
fn closing_guide_names_only_experts_that_exist_in_the_roster() {
    let guide = closing_guide_lines("spec-slug", &[]).join("\n");
    let segment = guide
        .split("派发 ")
        .nth(1)
        .and_then(|rest| rest.split(" 三个子代理").next())
        .expect("收尾指引应含派发段");
    let roster = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/experts");
    let normalized = segment.replace(" 与 ", "、");
    let names: Vec<&str> = normalized.split('、').map(str::trim).collect();
    assert!(names.len() >= 3, "派发段应点名三位专家：{guide}");
    for name in names {
        assert!(
            roster.join(format!("{name}.md")).is_file(),
            "收尾指引点名了名册外的专家 {name}；名册：{}",
            roster.display()
        );
    }
}
