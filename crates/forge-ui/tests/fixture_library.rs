//! 走查夹具库集成测试（G8）：每构造函数一条读回用例 + 全量叠加的计数核对。
// 集成测装配失败应立即 panic 暴露，而非静默降级；读回帮手不在 #[test] 内，需显式豁免。
#![expect(clippy::expect_used, reason = "读回失败即红，不静默降级")]
#![expect(clippy::panic, reason = "读回失败即红，不静默降级")]
//! 夹具经生产写径落临时库，本测试只经读面（list_specs / list_bugs / task_stats /
//! list_roadmaps / get_bug / spec_detail_card / task_detail_card）读回断言，
//! 防夹具静默腐烂。

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;

use fixtures::{
    FIX_DAG_SLUG, FIX_ERROR_TYPES, FIX_MULTIGOAL_SLUG, FIX_PROJECT_KEY, FIX_PROJECT_KEY_B,
    FIX_SETTLE_SLUG, FIX_TASK_CHAIN_SLUG, FIX_TRANSITION_STATES_SLUG,
    FIX_WIDE_MILESTONE_SPEC_COUNT, FixtureEnv, MG_AC_DUAL, MG_AC_SINGLE, MG_AC_UNSETTLED,
    MG_AC_ZERO, ST_AC_DEBT, ST_AC_NINE, ST_PNG_REL, fx_bug_types_20, fx_dag, fx_docs, fx_history,
    fx_multi_roadmap, fx_recurrence_chain, fx_settlements, fx_spec_multigoal, fx_task_chain,
    fx_transition_states, fx_two_projects,
};
use forge_dispatch::studio_read::{
    SpecDetailCard, TaskDetailCard, TaskDetailCardInput, types::AcEvidence,
};
use forge_spec::machines::SpecStatus;

/// deps / waiting_on_me 边条目按成员集合取值（读面去重语义归缺陷链台账 bug）。
fn ids_of(items: &[String]) -> std::collections::BTreeSet<&str> {
    items.iter().map(String::as_str).collect()
}

fn ac_of<'a>(card: &'a SpecDetailCard, text: &str) -> &'a AcEvidence {
    card.goals
        .iter()
        .flat_map(|goal| goal.acs.iter())
        .find(|ac| ac.text == text)
        .unwrap_or_else(|| panic!("夹具 AC 缺失：{text}"))
}

fn task_detail_input(local_id: &str) -> TaskDetailCardInput {
    TaskDetailCardInput {
        slug: FIX_SETTLE_SLUG.to_owned(),
        local_id: local_id.to_owned(),
    }
}

#[test]
fn two_projects_read_back_via_list_specs() {
    let env = FixtureEnv::create();
    fx_two_projects(&env);

    let specs = env.specs();
    let a = specs
        .list_specs(FIX_PROJECT_KEY, None)
        .expect("读回项目 A specs 失败");
    let b = specs
        .list_specs(FIX_PROJECT_KEY_B, None)
        .expect("读回项目 B specs 失败");
    assert_eq!(a.len(), 1, "项目 A 应恰 1 份夹具 spec");
    assert_eq!(b.len(), 1, "项目 B 应恰 1 份夹具 spec");
    assert_eq!(a[0].status, SpecStatus::AwaitingApproval);
    assert_eq!(b[0].status, SpecStatus::Approved);
    let stats = fixtures::stats_of(&env, "无-此项目");
    assert_eq!(stats.total, 0, "未建任务容器前 task_stats 应为 0");
}

#[test]
fn multi_roadmap_read_back_with_ownership() {
    let env = FixtureEnv::create();
    let fx = fx_multi_roadmap(&env);

    let specs = env.specs();
    let roadmaps = specs
        .list_roadmaps(FIX_PROJECT_KEY)
        .expect("读回路线图失败");
    assert_eq!(roadmaps.len(), 2, "夹具应含 2 条路线图");
    // 清单排序键在夹具固定时钟下同刻，先后由 id 决定：按成员集合断言归属。
    let listed: std::collections::BTreeSet<_> =
        roadmaps.iter().map(|row| row.id.as_str()).collect();
    let built: std::collections::BTreeSet<_> = fx.roadmap_ids.iter().map(String::as_str).collect();
    assert_eq!(listed, built);

    let m1 = specs
        .list_milestones(&fx.roadmap_ids[0])
        .expect("读回里程碑失败");
    let m2 = specs
        .list_milestones(&fx.roadmap_ids[1])
        .expect("读回里程碑失败");
    assert_eq!(m1.len(), 2);
    assert_eq!(m2.len(), 2);
    for milestone in m1.iter().chain(m2.iter()) {
        assert_eq!(
            milestone.status,
            forge_spec::machines::ObjectiveStatus::AwaitingAcceptance,
            "夹具里程碑应流转到待验收"
        );
    }

    let wide = specs
        .list_milestone_specs(&fx.wide_milestone_id)
        .expect("读回宽里程碑 specs 失败");
    assert_eq!(
        wide.len(),
        FIX_WIDE_MILESTONE_SPEC_COUNT,
        "宽里程碑应挂 6 份子 spec（跨每批 5 个）"
    );
    let expected_chain = [
        SpecStatus::Draft,
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::Completed,
    ];
    let status_rank = |status: SpecStatus| {
        expected_chain
            .iter()
            .position(|step| *step == status)
            .expect("夹具子 spec 状态不在规格状态链上")
    };
    let mut actual_ranks: Vec<usize> = wide.iter().map(|row| status_rank(row.status)).collect();
    actual_ranks.sort_unstable();
    assert_eq!(
        actual_ranks,
        (0..expected_chain.len()).collect::<Vec<_>>(),
        "宽里程碑子 spec 应铺满规格状态链"
    );

    let independent = specs
        .find_spec(FIX_PROJECT_KEY, fx.independent_spec_slug)
        .expect("读回独立 spec 失败")
        .expect("独立 spec 缺失");
    assert!(independent.milestone_id.is_none(), "独立 spec 不应挂里程碑");

    let goals = specs
        .get_spec(FIX_PROJECT_KEY, fx.independent_spec_slug)
        .expect("读回独立 spec 详情失败")
        .expect("独立 spec 缺失")
        .goals;
    assert_eq!(goals.len(), 2, "夹具 spec 应含 2 个 Goal");
    assert!(
        goals.iter().all(|goal| goal.acs.len() == 3),
        "每个 Goal 应含 3 条 AC"
    );
}

#[test]
fn task_chain_read_back_with_fix_card() {
    let env = FixtureEnv::create();
    let fx = fx_task_chain(&env);

    let stats = fixtures::stats_of(&env, FIX_TASK_CHAIN_SLUG);
    assert_eq!(stats.total, 5, "4 张链卡 + 1 张修复卡");
    assert_eq!(stats.by_status.get("completed"), Some(&1));
    assert_eq!(stats.by_status.get("blocked"), Some(&1), "阻塞源 t-mid");
    assert_eq!(stats.by_status.get("in_progress"), Some(&1));
    assert_eq!(stats.by_status.get("pending"), Some(&2), "t-tail 与修复卡");
    assert_eq!(
        stats.unmet_pending, 1,
        "t-tail 的前置 t-mid 受阻；修复卡无前置"
    );

    let cards = fixtures::tasks_of(&env, FIX_TASK_CHAIN_SLUG);
    let fix_card = cards
        .iter()
        .find(|card| card.task_id == fx.fix_card_task_id)
        .expect("修复卡缺失");
    assert_eq!(fix_card.local_id, fx.fix_card_local_id);
    let source = fix_card
        .source_task
        .as_ref()
        .expect("修复卡应带 fix_of 源任务");
    assert_eq!(
        (source.slug.as_str(), source.local_id.as_str()),
        (FIX_TASK_CHAIN_SLUG, "t-mid"),
        "修复卡应 fix_of 阻塞源 t-mid"
    );
}

#[test]
fn transition_states_cover_dialog_shapes() {
    let env = FixtureEnv::create();
    fx_transition_states(&env);

    let specs = env.specs();
    let draft = specs
        .find_spec(FIX_PROJECT_KEY, "fx-state-draft")
        .expect("读回草稿 spec 失败")
        .expect("草稿 spec 缺失");
    let ready = specs
        .find_spec(FIX_PROJECT_KEY, "fx-state-ready")
        .expect("读回待批准 spec 失败")
        .expect("待批准 spec 缺失");
    assert_eq!(draft.status, SpecStatus::Draft, "禁用态：草稿无可选边");
    assert_eq!(ready.status, SpecStatus::AwaitingApproval, "可提交态");

    let stats = fixtures::stats_of(&env, FIX_TRANSITION_STATES_SLUG);
    assert_eq!(stats.total, 3);
    assert_eq!(stats.by_status.get("pending"), Some(&1));
    assert_eq!(stats.by_status.get("in_progress"), Some(&1));
    assert_eq!(stats.by_status.get("blocked"), Some(&1));
}

#[test]
fn docs_fixture_writes_real_and_broken_png() {
    let env = FixtureEnv::create();
    let fx = fx_docs(&env);

    let decoded = image::open(&fx.png_path).expect("真 PNG 应可解码");
    assert_eq!((decoded.width(), decoded.height()), (8, 8));
    let broken = image::open(&fx.broken_png_path).expect_err("损坏 PNG 应解码失败");
    assert!(
        matches!(broken, image::ImageError::Decoding(_)),
        "损坏 PNG 应报解码错误：{broken:?}"
    );
    assert!(!fx.missing_png_path.exists(), "缺失路径不应真实存在");

    let spec = env
        .specs()
        .find_spec(FIX_PROJECT_KEY, fx.spec_slug)
        .expect("读回证据 spec 失败")
        .expect("证据 spec 缺失");
    assert_eq!(spec.title, "夹具证据文档");
}

#[test]
fn history_fixture_records_transitions() {
    let env = FixtureEnv::create();
    let fx = fx_history(&env);

    assert!(
        fx.transition_count >= 2,
        "修订记录夹具应 ≥2 条流转记录，实际 {}",
        fx.transition_count
    );
}

#[test]
fn bug_types_fixture_reaches_twenty_error_types() {
    let env = FixtureEnv::create();
    fx_bug_types_20(&env);

    let page = fixtures::bugs_of(&env, FIX_PROJECT_KEY);
    assert_eq!(page.total, FIX_ERROR_TYPES.len() as u64);
    let distinct: std::collections::BTreeSet<_> = page
        .cards
        .iter()
        .filter_map(|card| card.row.error_type.clone())
        .collect();
    assert_eq!(
        distinct.len(),
        FIX_ERROR_TYPES.len(),
        "错误类型应 22 个互异"
    );
}

#[test]
fn recurrence_chain_read_back_via_get_bug() {
    let env = FixtureEnv::create();
    let fx = fx_recurrence_chain(&env);

    let response = env
        .bugs()
        .get_bug(&fx.bug_ids[2])
        .expect("读回复发链末端失败");
    let chain = response.chain.expect("复发链末端应带链上下文");
    // 链内条目按 created_at + id 排序，夹具时钟固定同一时刻，序与索引由 id 决定：
    // 只断言链长与成员，不断言具体索引。
    assert_eq!(chain.length, 3);
    let member_ids: std::collections::BTreeSet<_> = chain
        .entries
        .iter()
        .map(|card| card.row.id.as_str())
        .collect();
    let fixture_ids: std::collections::BTreeSet<_> =
        fx.bug_ids.iter().map(String::as_str).collect();
    assert_eq!(member_ids, fixture_ids, "链成员应为夹具三环 bug");
}

/// 多目标夹具读回：经 spec_detail_card 断言 AC 命中关系（多任务分组 / 单命中 /
/// 零命中 / 无结算）、检查点指标与带 container_slug 的 Bug 卡。
#[test]
fn multigoal_fixture_read_back_with_ac_hit_relations() {
    let env = FixtureEnv::create();
    let fx = fx_spec_multigoal(&env);

    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let card =
        forge_dispatch::studio_read::spec_detail::spec_detail_card(&conn, FIX_MULTIGOAL_SLUG)
            .expect("读回多目标 spec 详情失败");
    assert_eq!(
        card.head.status,
        forge_spec::spec_status_to_str(SpecStatus::AwaitingAcceptance),
        "页头「打回 / 验收通过」按钮的前置状态"
    );

    let dual = ac_of(&card, MG_AC_DUAL);
    assert_eq!(dual.status, "met", "双命中 AC：命中任务全结算 met");
    assert_eq!(dual.tasks.len(), 2, "AC↔多任务命中（多任务分组两条连线）");
    let commits: std::collections::BTreeSet<_> = dual
        .tasks
        .iter()
        .map(|t| t.commit.as_deref().expect("命中 ref 带提交哈希"))
        .collect();
    assert_eq!(
        commits,
        std::collections::BTreeSet::from(["fx-commit-dual-a", "fx-commit-dual-b"]),
        "命中 ref 带各任务提交哈希"
    );
    assert!(
        dual.tasks
            .iter()
            .all(|t| t.gate.as_deref() == Some("compile:1 fmt:1 lint:1 test:1")),
        "命中 ref gates 摘要为全绿四门"
    );
    let zero = ac_of(&card, MG_AC_ZERO);
    assert_eq!(zero.status, "no-task-data", "零命中 AC 三态");
    assert_eq!(zero.tasks, Vec::new(), "零命中 AC 无任务连线");
    let single = ac_of(&card, MG_AC_SINGLE);
    assert_eq!(single.status, "met");
    assert_eq!(single.tasks.len(), 1);
    let unsettled = ac_of(&card, MG_AC_UNSETTLED);
    assert_eq!(unsettled.status, "unmet", "命中任务无结算 → 未达标");
    assert_eq!(
        unsettled.tasks.len(),
        1,
        "无结算命中 ref 在场（AC 连线画到命中任务）"
    );
    let ref_unsettled = &unsettled.tasks[0];
    assert!(
        ref_unsettled.commit.is_none()
            && ref_unsettled.gate.is_none()
            && ref_unsettled.artifacts.is_empty()
            && ref_unsettled.debt.is_none(),
        "无结算命中 ref 证据字段为空（证据只来自 settlement）"
    );

    assert_eq!(card.kpi.tasks_total, 4);
    assert_eq!(card.kpi.ac_met, 2, "双命中 + 单命中两条 AC 达标");
    assert_eq!(card.kpi.ac_total, 4);
    assert_eq!(
        card.inspector.checkpoints.total, 1,
        "append_checkpoint 写径落一行检查点（右栏指标）"
    );
    assert_eq!(card.bugs.len(), 1, "带 container_slug 的 Bug 卡有值");
    assert_eq!(card.bugs[0].id, fx.bug_id);
}

/// 九段齐全任务读回：brief / acs / scope / context / 前置后继 / 结算 /
/// 运行证据 / 挂接会话 / 修订记录，九段逐段在场。
fn assert_nine_segments(nine: &TaskDetailCard, png_path: &std::path::Path) {
    assert_eq!(
        nine.query.task.brief.as_deref(),
        Some("九段夹具简报"),
        "段：brief"
    );
    assert_eq!(nine.query.task.acceptance_criteria.len(), 1, "段：acs");
    let expected_scope = serde_json::json!({
        "modified": ["crates/forge-ui/tests/visual/fixtures.rs"]
    });
    assert_eq!(
        nine.query
            .task
            .scope
            .as_ref()
            .expect("段：scope")
            .get("modified"),
        expected_scope.get("modified"),
        "段：scope 携改动文件键"
    );
    assert_eq!(
        nine.query
            .task
            .context
            .as_ref()
            .expect("段：context")
            .get("CONVENTIONS")
            .and_then(serde_json::Value::as_str),
        Some("docs/conventions/coding.md#test-deps"),
        "段：context 携约定键"
    );
    let prerequisites = nine.query.prerequisites.as_ref().expect("前置节缺席");
    assert_eq!(prerequisites.len(), 1, "段：前置");
    assert_eq!(prerequisites[0].local_id, "st-pre");
    assert_eq!(prerequisites[0].task_status, "completed");
    let waiting_on_me = nine.query.waiting_on_me.as_ref().expect("后继节缺席");
    assert_eq!(waiting_on_me.len(), 1, "段：后继");
    assert_eq!(waiting_on_me[0].local_id, "st-post");
    let settlement = nine.settlement.as_ref().expect("段：结算缺席");
    assert_eq!(settlement.result, "success");
    assert_eq!(settlement.commit_hash.as_deref(), Some("fx-commit-nine"));
    let evidence: serde_json::Value =
        serde_json::from_str(settlement.evidence_json.as_ref().expect("结算证据缺席"))
            .expect("结算证据 JSON 非法");
    let artifacts = evidence
        .pointer("/fields/runtimeEvidence/artifacts")
        .and_then(serde_json::Value::as_array)
        .expect("段：运行证据 artifacts 缺席");
    assert!(
        artifacts
            .iter()
            .any(|item| item.as_str() == Some(ST_PNG_REL)),
        "真 PNG 产物进结算证据（证据 chip 可开文档序列弹窗）"
    );
    assert!(png_path.exists(), "证据产物在盘上真实存在");
    let records = nine.query.records.as_ref().expect("修订记录节缺席");
    let verbs: std::collections::BTreeSet<_> = records.iter().map(|r| r.verb.as_str()).collect();
    assert!(
        verbs.contains("claim") && verbs.contains("submit"),
        "段：修订记录含 claim + submit 轨迹"
    );
    let sessions = nine.query.sessions.as_ref().expect("会话节缺席");
    assert_eq!(sessions.len(), 2, "段：挂接会话 link + record 双源各一");
    assert!(
        sessions
            .iter()
            .any(|card| card.source == forge_task::query::SessionLinkSource::Link),
        "派发会话 link 源"
    );
    assert!(
        sessions
            .iter()
            .any(|card| card.source == forge_task::query::SessionLinkSource::Record),
        "执行会话 record 源"
    );
}

/// 双结算读面取 seq 最大：同任务旧 success（seq 1）新 blocked（seq 2）。
fn assert_double_settlement_latest_wins(double: &TaskDetailCard) {
    let latest = double.settlement.as_ref().expect("双结算记录缺席");
    assert_eq!(latest.seq, 2, "读面取 seq 最大者");
    assert_eq!(latest.result, "blocked", "新结算 blocked 覆盖旧 success");
}

/// 欠账申报进结算证据（欠账 pill 数据源）。
fn assert_debt_read_back(debt: &TaskDetailCard) {
    let debt_settlement = debt.settlement.as_ref().expect("欠账结算缺席");
    let debt_evidence: serde_json::Value = serde_json::from_str(
        debt_settlement
            .evidence_json
            .as_ref()
            .expect("欠账证据缺席"),
    )
    .expect("欠账证据 JSON 非法");
    assert_eq!(
        debt_evidence
            .pointer("/fields/evidenceDebt/suite")
            .and_then(serde_json::Value::as_str),
        Some("e2e"),
        "欠账申报 suite 进读面"
    );
}

/// AC 证据读面：两条 AC 各带命中 ref（PNG 产物 / 欠账）。
fn assert_settlement_ac_evidence(card: &SpecDetailCard) {
    let nine_ac = ac_of(card, ST_AC_NINE);
    assert_eq!(nine_ac.status, "met", "九段任务结算 success + met → 达标");
    assert!(
        nine_ac
            .tasks
            .iter()
            .any(|t| t.artifacts.iter().any(|a| a == ST_PNG_REL)),
        "AC 证据行携带 PNG 产物"
    );
    let debt_ac = ac_of(card, ST_AC_DEBT);
    assert!(
        debt_ac
            .tasks
            .iter()
            .any(|t| t.debt.as_deref() == Some("e2e")),
        "AC 证据行携带欠账 pill 数据源"
    );
}

/// 结算夹具读回：经 task_detail_card 断言九段齐全、双结算取新（seq 最大）、
/// 欠账与真 PNG 产物进结算证据。
#[test]
fn settlements_fixture_read_back_via_task_detail_card() {
    let env = FixtureEnv::create();
    let fx = fx_settlements(&env);

    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let read = |local_id: &str| {
        forge_dispatch::studio_read::task_detail::task_detail_card(
            &conn,
            &task_detail_input(local_id),
        )
        .expect("读回任务详情失败")
    };
    let nine = read("st-nine");
    assert_nine_segments(&nine, &fx.png_path);

    let double = read("st-double");
    assert_double_settlement_latest_wins(&double);

    let debt = read("st-debt");
    assert_debt_read_back(&debt);

    let card = forge_dispatch::studio_read::spec_detail::spec_detail_card(&conn, FIX_SETTLE_SLUG)
        .expect("读回结算 spec 详情失败");
    assert_settlement_ac_evidence(&card);
}

/// DAG 夹具读回：经 spec_detail_card 断言菱形 + 双入双出、>20 容器任务与泳道四态卡。
#[test]
fn dag_fixture_read_back_with_diamond_and_swimlanes() {
    let env = FixtureEnv::create();
    let fx = fx_dag(&env);

    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let card = forge_dispatch::studio_read::spec_detail::spec_detail_card(&conn, FIX_DAG_SLUG)
        .expect("读回 DAG spec 详情失败");
    assert_eq!(
        card.tasks.len(),
        fx.task_total,
        "容器任务总数（6 菱形 + 21 填充）"
    );
    assert!(card.tasks.len() > 20, "容器任务 > 20 验「展开更多」");

    let by_local = |local_id: &str| -> &_ {
        card.tasks
            .iter()
            .find(|task| task.local_id == local_id)
            .unwrap_or_else(|| panic!("夹具任务缺失：{local_id}"))
    };
    let source = by_local("d-a");
    let left = by_local("d-b");
    let right = by_local("d-c");
    let join = by_local("d-d");
    let out_left = by_local("d-e");
    let out_right = by_local("d-f");

    // 边按成员集合断言（deps / waiting_on_me 的条目去重语义归读面缺陷链，
    // 台账 bug 已登记：load_edges 双向查询后 dedup 只删相邻重复，边条目成对重复）。
    let fork_ids = ids_of(&source.waiting_on_me);
    assert_eq!(
        fork_ids,
        std::collections::BTreeSet::from([left.id.as_str(), right.id.as_str()]),
        "菱形分叉：源双出指向 d-b / d-c"
    );
    assert_eq!(
        ids_of(&left.deps),
        std::collections::BTreeSet::from([source.id.as_str()]),
        "菱形左支入边"
    );
    assert_eq!(
        ids_of(&right.deps),
        std::collections::BTreeSet::from([source.id.as_str()]),
        "菱形右支入边"
    );
    assert_eq!(
        ids_of(&join.deps),
        std::collections::BTreeSet::from([left.id.as_str(), right.id.as_str()]),
        "菱形汇点双入：来自 d-b / d-c"
    );
    let out_ids = ids_of(&join.waiting_on_me);
    assert_eq!(
        out_ids,
        std::collections::BTreeSet::from([out_left.id.as_str(), out_right.id.as_str()]),
        "双入双出节点：双出指向 d-e / d-f"
    );

    let statuses: std::collections::BTreeSet<_> =
        card.tasks.iter().map(|task| task.status.as_str()).collect();
    for status in ["pending", "in_progress", "blocked", "completed"] {
        assert!(statuses.contains(status), "泳道四态缺卡：{status}");
    }
    assert_eq!(by_local("d-a").status, "completed");
    assert_eq!(by_local("d-b").status, "in_progress");
    assert_eq!(by_local("d-c").status, "blocked");
}

#[test]
fn full_fixture_suite_counts_match_expected() {
    let env = FixtureEnv::create();
    fx_two_projects(&env);
    fx_multi_roadmap(&env);
    fx_task_chain(&env);
    fx_transition_states(&env);
    fx_docs(&env);
    fx_history(&env);
    fx_bug_types_20(&env);
    fx_recurrence_chain(&env);
    fx_spec_multigoal(&env);
    fx_settlements(&env);
    fx_dag(&env);

    // list_specs：项目 A = 两项目 1 + 多路线图 9 + 流转态 2 + 证据 1 + 修订 1
    // + 多目标 1 + 结算 1 + DAG 1；项目 B = 两项目 1。
    let specs = env.specs();
    let total_a = specs
        .list_specs(FIX_PROJECT_KEY, None)
        .expect("读回项目 A specs 失败")
        .len();
    let total_b = specs
        .list_specs(FIX_PROJECT_KEY_B, None)
        .expect("读回项目 B specs 失败")
        .len();
    assert_eq!(total_a, 17, "项目 A 夹具 spec 总数");
    assert_eq!(total_b, 1, "项目 B 夹具 spec 总数");

    // list_bugs：错误类型 22 + 复发链 3 + 多目标挂接 1。
    let bugs = fixtures::bugs_of(&env, FIX_PROJECT_KEY);
    assert_eq!(bugs.total, 26, "夹具 bug 总数");

    // task_stats：链容器 5 + 流转态 3 + 多目标 4 + 结算 5+1 修复卡 + DAG 27，项目合计 45。
    let chain = fixtures::stats_of(&env, FIX_TASK_CHAIN_SLUG);
    let states = fixtures::stats_of(&env, FIX_TRANSITION_STATES_SLUG);
    let multigoal = fixtures::stats_of(&env, FIX_MULTIGOAL_SLUG);
    let settlements = fixtures::stats_of(&env, FIX_SETTLE_SLUG);
    let dag = fixtures::stats_of(&env, FIX_DAG_SLUG);
    assert_eq!(
        chain.total + states.total + multigoal.total + settlements.total + dag.total,
        45,
        "夹具任务总数"
    );
}
