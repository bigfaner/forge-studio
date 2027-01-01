#![cfg(test)]

//! 单源领取回执渲染（api-usage §1 全部 8 个样本表驱动）与 `claim_task` rmcp 契约。

mod support;

use forge_dispatch::claim::{
    BusyTask, ClaimReceipt, ClaimedReceipt, EscalationItem, ScheduleBlockedReceipt,
    TriageRequiredReceipt,
};
use forge_mcp::render::{ProbeContext, render_claim_receipt};
use serde_json::{Value, json};
use support::{call_tool, fixed_expert_probe, project_key_of, session_with_expert_probe};

const INSTALLED: &str = "feature-builder";

fn claimed() -> ClaimedReceipt {
    ClaimedReceipt {
        task_id: "8c1f1111-2222-4333-8444-555566667777".to_owned(),
        slug: "spec-slug".to_owned(),
        local_id: "1.2".to_owned(),
        attempt_id: "a1111111-2222-4333-8444-555566667777".to_owned(),
        attempt_seq: 1,
        resumed: false,
        title: "实现 dispatch_events 单表迁移与按流查询".to_owned(),
        expert: Some(INSTALLED.to_owned()),
        diagnostics: Vec::new(),
    }
}

fn busy() -> BusyTask {
    BusyTask {
        task_id: "8c1f1111-2222-4333-8444-555566667777".to_owned(),
        slug: "spec-slug".to_owned(),
        local_id: Some("1.2".to_owned()),
        busy_secs: 420,
        worker_started: true,
        exited_without_submit: false,
    }
}

fn probe_ctx() -> ProbeContext<'static> {
    ProbeContext {
        session_id: "claude-code:test",
        project_root: None,
    }
}

#[test]
fn claimed_with_an_installed_expert_matches_the_api_usage_sample() {
    let text = render_claim_receipt(
        &ClaimReceipt::Claimed(claimed()),
        &*fixed_expert_probe(&[INSTALLED]),
        &probe_ctx(),
    );
    let expected = "\
✓ 已领取任务：spec-slug/1.2（第 1 次尝试）
- 任务 ID：8c1f1111-2222-4333-8444-555566667777
- 任务键：spec-slug/1.2
- 标题：实现 dispatch_events 单表迁移与按流查询
- 派发子代理：feature-builder
- 续接已中断任务：否

下一步：Agent(type=\"feature-builder\", prompt=\"forge-dispatch: kind=task; slug=spec-slug; local_id=1.2\")；不要把简报正文贴进主会话；本任务只派发这一次；worker 返回后只记录摘要，绝不代为调用 submit_task，然后直接结束本轮响应";
    assert_eq!(text, expected);
}

#[test]
fn claimed_with_a_missing_expert_reroutes_to_the_generic_worker() {
    let mut receipt = claimed();
    receipt.expert = Some("perf-tuner".to_owned());
    let text = render_claim_receipt(
        &ClaimReceipt::Claimed(receipt),
        &*fixed_expert_probe(&[INSTALLED]),
        &probe_ctx(),
    );
    let expected = "\
✓ 已领取任务：spec-slug/1.2（第 1 次尝试 · 指定专家未安装）
- 任务 ID：8c1f1111-2222-4333-8444-555566667777
- 任务键：spec-slug/1.2
- 标题：实现 dispatch_events 单表迁移与按流查询
- 指定专家：perf-tuner（未在当前宿主安装）
- 派发子代理：forge-worker（通用 worker）
- 续接已中断任务：否

下一步：Agent(type=\"forge-worker\", prompt=\"forge-dispatch: kind=task; slug=spec-slug; local_id=1.2\")；本任务只派发这一次；worker 返回后只记录摘要，绝不代为调用 submit_task，然后直接结束本轮响应";
    assert_eq!(text, expected);
}

#[test]
fn claimed_resume_and_generic_expert_shape_the_first_line_and_worker_line() {
    let mut receipt = claimed();
    receipt.resumed = true;
    receipt.attempt_seq = 2;
    receipt.expert = None;
    let text = render_claim_receipt(
        &ClaimReceipt::Claimed(receipt),
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    assert!(
        text.starts_with("✓ 已领取任务：spec-slug/1.2（第 2 次尝试 · 续接已中断任务）"),
        "{text}"
    );
    assert!(
        text.contains("- 派发子代理：forge-worker（通用 worker）"),
        "{text}"
    );
    assert!(text.contains("- 续接已中断任务：是"), "{text}");
    assert!(
        text.contains("Agent(type=\"forge-worker\", prompt=\"forge-dispatch: kind=task; slug=spec-slug; local_id=1.2\")"),
        "{text}"
    );
}

#[test]
fn triage_required_matches_the_api_usage_sample() {
    let text = render_claim_receipt(
        &ClaimReceipt::TriageRequired(TriageRequiredReceipt {
            task_id: "4b7d1111-2222-4333-8444-555566667777".to_owned(),
            slug: "spec-slug".to_owned(),
            local_id: "1.3".to_owned(),
            blocked_reason: "cargo gate 报 spec-slug 缺 rusqlite 白名单登记".to_owned(),
            attempts_used: 1,
            attempts_limit: 3,
            fix_chain_remaining: 5,
            direct_triage: false,
        }),
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let expected = "\
⚠ 需要阻塞处置：spec-slug/1.3
- 任务 ID：4b7d1111-2222-4333-8444-555566667777
- 任务键：spec-slug/1.3
- 受阻原因：cargo gate 报 spec-slug 缺 rusqlite 白名单登记
- 处置余量：已提交 1 / 3 次；剩余修复链深度 5

下一步：Agent(type=\"triage-analyst\", prompt=\"forge-dispatch: kind=triage; slug=spec-slug; local_id=1.3\")；收到报告与决策后调用 submit_triage(slug=\"spec-slug\", local_id=\"1.3\", decision=..., report=...)；不要自行建卡";
    assert_eq!(text, expected);
}

#[test]
fn triage_required_direct_triage_omits_triage_analyst_dispatch() {
    let text = render_claim_receipt(
        &ClaimReceipt::TriageRequired(TriageRequiredReceipt {
            task_id: "4b7d1111-2222-4333-8444-555566667777".to_owned(),
            slug: "spec-slug".to_owned(),
            local_id: "1.3".to_owned(),
            blocked_reason: "scope-mismatch: 缺少调用点文件".to_owned(),
            attempts_used: 0,
            attempts_limit: 3,
            fix_chain_remaining: 5,
            direct_triage: true,
        }),
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    assert!(
        !text.contains("triage-analyst"),
        "direct_triage must not dispatch triage-analyst: {text}"
    );
    assert!(
        !text.contains("Agent("),
        "direct_triage must not emit Agent(...) call: {text}"
    );
    assert!(
        text.contains("submit_triage(slug=\"spec-slug\", local_id=\"1.3\""),
        "direct_triage must instruct main agent to call submit_triage: {text}"
    );
}

#[test]
fn triage_in_progress_distinguishes_waiting_from_redispatch() {
    let base = |dispatched: bool| {
        render_claim_receipt(
            &ClaimReceipt::TriageInProgress {
                slug: "spec-slug".to_owned(),
                local_id: "1.3".to_owned(),
                analyst_dispatched: dispatched,
            },
            &*fixed_expert_probe(&[]),
            &probe_ctx(),
        )
    };
    let waiting = base(false);
    assert!(
        waiting.contains("- 状态：该受阻任务已发起处置，正在等待 submit_triage 提交决策结果"),
        "{waiting}"
    );
    assert!(waiting.contains("- 已派发处置子代理：否"), "{waiting}");
    assert!(
        waiting.contains("Agent(type=\"triage-analyst\", prompt=\"forge-dispatch: kind=triage; slug=spec-slug; local_id=1.3\")"),
        "{waiting}"
    );
    let dispatched = base(true);
    assert!(
        dispatched.contains(
            "等待已派发的 triage-analyst 返回；若它已结束却没有提交，按下面同样方式再派发一次"
        ),
        "{dispatched}"
    );
    assert!(
        dispatched.contains("- 已派发处置子代理：是"),
        "{dispatched}"
    );
    assert!(
        dispatched.contains("Agent(type=\"triage-analyst\""),
        "重派形态同样给出派发伪代码：{dispatched}"
    );
}

#[test]
fn concurrency_limit_reached_matches_the_api_usage_sample() {
    let text = render_claim_receipt(
        &ClaimReceipt::ConcurrencyLimitReached { busy: vec![busy()] },
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let expected = "\
⏳ 达到并发上限：spec-slug/1.2 正在进行中
- 任务键：spec-slug/1.2
- 已进行时长：420 秒
- worker 已启动：是
- worker 已结束却未结算：否

下一步：等待执行中 worker 完成并由其自行调用 submit_task；若「worker 已结束却未结算」为「是」，须先向用户说明并征得同意，再调用 transition_task(slug=\"spec-slug\", local_id=\"1.2\", to_status=\"interrupted\", reason=\"...\") 后重新 claim_task；绝不代为调用 submit_task";
    assert_eq!(text, expected);
}

#[test]
fn schedule_blocked_matches_the_api_usage_sample() {
    let text = render_claim_receipt(
        &ClaimReceipt::ScheduleBlocked(ScheduleBlockedReceipt {
            chain_id: "ch-1".to_owned(),
            slug: "spec-slug".to_owned(),
            reason_code: "prev_not_completed".to_owned(),
            reason: "上一节点 task-kernel 尚未登记 retro-done 收口".to_owned(),
            current_head: "task-kernel".to_owned(),
            chain: vec!["task-kernel".to_owned(), "spec-slug".to_owned()],
        }),
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let expected = "\
✗ 编排门拒绝：容器 spec-slug 暂不可领取
- 任务键：spec-slug（容器）
- 原因：上一节点 task-kernel 尚未登记 retro-done 收口
- 原因代码：prev_not_completed
- 当前链头：task-kernel
- 编排链：task-kernel → spec-slug

下一步：向用户如实转达编排链顺序；请先推进链头容器 task-kernel 完成收口，或经用户同意后用 update_schedule / stop_schedule 调整编排链";
    assert_eq!(text, expected);
}

#[test]
fn awaiting_human_lists_the_pending_escalations() {
    let text = render_claim_receipt(
        &ClaimReceipt::AwaitingHuman {
            items: vec![EscalationItem {
                kind: "triage_over_limit".to_owned(),
                task_key: "spec-slug/1.3".to_owned(),
                detail: "处置提交已达 3 次上限".to_owned(),
                opened_at: "2026-12-14T03:10:00.000Z".to_owned(),
            }],
        },
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let expected = "\
⚠ 运行待裁决：容器存在需人工介入的事项
- 待裁决数：1
- 待裁决 1：[triage_over_limit] spec-slug/1.3 — 处置提交已达 3 次上限（2026-12-14T03:10:00.000Z）

下一步：将上述待裁决事项完整转达给用户并暂停该容器推进；待用户裁决并解除对应状态后再调用 claim_task 恢复";
    assert_eq!(text, expected);
}

#[test]
fn no_claimable_tasks_inlines_the_closing_guide_with_the_review_list() {
    let text = render_claim_receipt(
        &ClaimReceipt::NoClaimableTasks {
            slug: "spec-slug".to_owned(),
            review_pending: vec!["1.1".to_owned(), "1.2".to_owned(), "1.3".to_owned()],
        },
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let expected = "\
✓ 没有可领取任务：容器 spec-slug 本轮执行完毕（已解除活跃会话绑定）
- 待复核任务：1.1、1.2、1.3
- 收尾指引（按序执行，无需另读外部文件）：
  1. 交叉评审：并行派发 architect、code-reviewer 与 ac-auditor 三个子代理交叉评审本容器交付，并对照真实代码与测试证据逐张核对已完成且带判据的任务（1.1、1.2、1.3），调用 review_task_ac(slug=\"spec-slug\", local_id=\"<id>\", results=[...])
  2. 返工重跑：若评审发现阻断问题或任意任务复核未达成，内核会自动把对应任务转已中断并派生修复卡——此时再调用 claim_task(slug=\"spec-slug\") 重开运行、重新绑定本会话并派发修复卡
  3. 复盘与收尾：待全部任务复核通过且无待修卡后，结合三方评审意见与执行过程做一次复盘（提炼可沉淀为 lint/脚本/技能的改进项），再调用 record_impl_checkpoint(slug=\"spec-slug\", mark=\"retro-done\") 落库四项飞轮指标并推进编排链与规格目标

下一步：从第 1 步开始派 architect、code-reviewer 与 ac-auditor 交叉评审，并对 1.1、1.2、1.3 逐张执行 review_task_ac；全部通过且无待修卡后做复盘并调用 record_impl_checkpoint(slug=\"spec-slug\", mark=\"retro-done\")";
    assert_eq!(text, expected);

    let empty = render_claim_receipt(
        &ClaimReceipt::NoClaimableTasks {
            slug: "spec-slug".to_owned(),
            review_pending: Vec::new(),
        },
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    assert!(empty.contains("- 待复核任务：无"), "{empty}");
    assert!(
        empty.ends_with("下一步：直接调用 record_impl_checkpoint(slug=\"spec-slug\", mark=\"retro-done\") 完成容器收尾"),
        "{empty}"
    );
}

#[test]
fn every_receipt_form_is_pure_three_part_text_without_json_or_brief_body() {
    let receipts = [
        ClaimReceipt::Claimed(claimed()),
        ClaimReceipt::TriageRequired(TriageRequiredReceipt {
            task_id: "t".to_owned(),
            slug: "spec-slug".to_owned(),
            local_id: "1.3".to_owned(),
            blocked_reason: "原因".to_owned(),
            attempts_used: 0,
            attempts_limit: 3,
            fix_chain_remaining: 5,
            direct_triage: false,
        }),
        ClaimReceipt::ConcurrencyLimitReached { busy: vec![busy()] },
        ClaimReceipt::NoClaimableTasks {
            slug: "spec-slug".to_owned(),
            review_pending: Vec::new(),
        },
    ];
    for receipt in &receipts {
        let text = render_claim_receipt(receipt, &*fixed_expert_probe(&[]), &probe_ctx());
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() >= 2, "回执至少首行 + 下一步：{text}");
        assert!(
            lines.last().expect("last").starts_with("下一步："),
            "{text}"
        );
        assert!(
            text.lines().filter(|l| l.starts_with('-')).count()
                == text
                    .lines()
                    .skip(1)
                    .take_while(|l| l.starts_with('-'))
                    .count(),
            "`-` 事实行连续排在首行之后：{text}"
        );
        assert!(!text.contains("json:"), "成功回执不夹 JSON：{text}");
        assert!(!text.contains("## 任务目标"), "回执不含简报正文：{text}");
        assert!(!text.contains("hook"), "回执不解释 hook 行为：{text}");
    }
}

fn project_path(session: &support::TestSession) -> String {
    session.project_root.to_string_lossy().into_owned()
}

async fn seed_task(session: &support::TestSession, slug: &str, expert: Option<&str>) {
    call_tool(
        session,
        "add_tasks",
        json!({
            "slug": slug,
            "tasks": [{
                "local_id": "1.2",
                "title": "实现 dispatch_events 单表迁移与按流查询",
                "brief": "在调度域实现 v1 迁移并通过计划验证。",
                "expert": expert,
                "tiers": ["internal-api"],
                "acceptance_criteria": ["只新增一张只追加表"],
                "priority": "P0",
                "complexity": "medium",
            }],
            "project_path": project_path(session),
        }),
    )
    .await
    .expect("add_tasks 应成功");
}

fn claim_args(session: &support::TestSession, slug: &str) -> Value {
    json!({
        "slug": slug,
        "session_id": format!("claude-code:{}", project_key_of(&session.project_root)),
        "cwd": project_path(session),
    })
}

#[tokio::test]
async fn claim_task_without_session_params_is_rejected_with_the_error_envelope() {
    let session = session_with_expert_probe(&[INSTALLED]);
    seed_task(&session, "claim-spec", Some(INSTALLED)).await;
    let err = call_tool(
        &session,
        "claim_task",
        json!({ "slug": "claim-spec", "project_path": project_path(&session) }),
    )
    .await
    .expect_err("缺会话参数应拒绝");
    assert_eq!(err.code, "ERR_SESSION_CONTEXT_MISSING", "{err}");
    assert!(
        err.data["hint"]
            .as_str()
            .expect("hint")
            .contains("forge install"),
        "错误信封携带 hint：{err}"
    );
}

#[tokio::test]
async fn claim_task_receipt_carries_task_identity_expert_and_dispatch_pseudocode() {
    let session = session_with_expert_probe(&[INSTALLED]);
    seed_task(&session, "claim-spec", Some(INSTALLED)).await;
    let receipt = call_tool(&session, "claim_task", claim_args(&session, "claim-spec"))
        .await
        .expect("claim_task 应成功");
    assert!(
        receipt.starts_with("✓ 已领取任务：claim-spec/1.2（第 1 次尝试）"),
        "首行含任务键：{receipt}"
    );
    for line in [
        "- 任务 ID：",
        "- 任务键：claim-spec/1.2",
        "- 标题：实现 dispatch_events 单表迁移与按流查询",
        "- 派发子代理：feature-builder",
    ] {
        assert!(receipt.contains(line), "回执缺「{line}」：{receipt}");
    }
    assert!(
        receipt.contains(
            "Agent(type=\"feature-builder\", prompt=\"forge-dispatch: kind=task; slug=claim-spec; local_id=1.2\")"
        ),
        "下一步给出宿主无关派发伪代码：{receipt}"
    );
    assert!(!receipt.contains("## 任务目标"), "零简报正文：{receipt}");
    assert!(
        !receipt.contains("在调度域实现 v1 迁移"),
        "零简报正文：{receipt}"
    );

    let busy = call_tool(&session, "claim_task", claim_args(&session, "claim-spec"))
        .await
        .expect("并发上限回执");
    assert!(
        busy.starts_with("⏳ 达到并发上限：claim-spec/1.2 正在进行中"),
        "{busy}"
    );
    assert!(busy.contains("- worker 已启动：否"), "{busy}");
}

#[tokio::test]
async fn claim_task_reroutes_to_the_generic_worker_when_the_expert_is_missing() {
    let session = session_with_expert_probe(&[]);
    seed_task(&session, "claim-miss", Some(INSTALLED)).await;
    let receipt = call_tool(&session, "claim_task", claim_args(&session, "claim-miss"))
        .await
        .expect("claim_task 应成功");
    assert!(
        receipt.starts_with("✓ 已领取任务：claim-miss/1.2（第 1 次尝试 · 指定专家未安装）"),
        "{receipt}"
    );
    assert!(
        receipt.contains("- 指定专家：feature-builder（未在当前宿主安装）"),
        "{receipt}"
    );
    assert!(
        receipt.contains("- 派发子代理：forge-worker（通用 worker）"),
        "{receipt}"
    );
    assert!(
        receipt.contains("Agent(type=\"forge-worker\", prompt=\"forge-dispatch: kind=task; slug=claim-miss; local_id=1.2\")"),
        "{receipt}"
    );
}

#[test]
fn closing_guide_names_only_experts_that_exist_in_the_roster() {
    let text = render_claim_receipt(
        &ClaimReceipt::NoClaimableTasks {
            slug: "spec-slug".to_owned(),
            review_pending: vec!["1.1".to_owned()],
        },
        &*fixed_expert_probe(&[]),
        &probe_ctx(),
    );
    let segment = text
        .split("派发 ")
        .nth(1)
        .and_then(|rest| rest.split(" 三个子代理").next())
        .expect("收尾指引应含派发段");
    let roster = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/experts");
    let normalized = segment.replace(" 与 ", "、");
    let names: Vec<&str> = normalized.split('、').map(str::trim).collect();
    assert!(names.len() >= 3, "派发段应点名三位专家：{text}");
    for name in names {
        assert!(
            roster.join(format!("{name}.md")).is_file(),
            "收尾指引点名了名册外的专家 {name}；名册：{}",
            roster.display()
        );
    }
}
