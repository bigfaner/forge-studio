//! 走查夹具库集成测试（G8）：每构造函数一条读回用例 + 全量叠加的计数核对。
//! 夹具经生产写径落临时库，本测试只经读面（list_specs / list_bugs / task_stats /
//! list_roadmaps / get_bug）读回断言，防夹具静默腐烂。

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;

use fixtures::{
    FIX_ERROR_TYPES, FIX_PROJECT_KEY, FIX_PROJECT_KEY_B, FIX_TASK_CHAIN_SLUG,
    FIX_TRANSITION_STATES_SLUG, FIX_WIDE_MILESTONE_SPEC_COUNT, FixtureEnv, fx_bug_types_20,
    fx_docs, fx_history, fx_multi_roadmap, fx_recurrence_chain, fx_task_chain,
    fx_transition_states, fx_two_projects,
};
use forge_spec::machines::SpecStatus;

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

    // list_specs：项目 A = 两项目 1 + 多路线图 9 + 流转态 2 + 证据 1 + 修订 1；
    // 项目 B = 两项目 1。
    let specs = env.specs();
    let total_a = specs
        .list_specs(FIX_PROJECT_KEY, None)
        .expect("读回项目 A specs 失败")
        .len();
    let total_b = specs
        .list_specs(FIX_PROJECT_KEY_B, None)
        .expect("读回项目 B specs 失败")
        .len();
    assert_eq!(total_a, 14, "项目 A 夹具 spec 总数");
    assert_eq!(total_b, 1, "项目 B 夹具 spec 总数");

    // list_bugs：错误类型 22 + 复发链 3。
    let bugs = fixtures::bugs_of(&env, FIX_PROJECT_KEY);
    assert_eq!(bugs.total, 25, "夹具 bug 总数");

    // task_stats：链容器 5 张 + 流转态容器 3 张，项目合计 8。
    let chain = fixtures::stats_of(&env, FIX_TASK_CHAIN_SLUG);
    let states = fixtures::stats_of(&env, FIX_TRANSITION_STATES_SLUG);
    assert_eq!(chain.total + states.total, 8, "夹具任务总数");
}
