//! 真实规模造数器取证测试（studio-shell-common 8.2）：`#[ignore]`，仅收口跑。
//! 构造走生产写径，断言只经公开读面（list_specs / task_stats / bug_stats /
//! list_roadmaps / list_milestones）核对规模阈值。

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
pub mod project_seed;

use fixtures::FIX_PROJECT_KEY;
use fixtures::scale::SCALE_CHAINS;
use fixtures::scale::fx_scale_real;
use forge_project::service::BugStatsInput;
use forge_task::list::{TaskStatsInput, task_stats};

#[test]
#[ignore = "真实规模取证，仅收口跑"]
fn scale_fixture_reaches_real_scale() {
    let env = fixtures::FixtureEnv::create();
    let build = fx_scale_real(&env);

    let specs = env
        .specs()
        .list_specs(FIX_PROJECT_KEY, None)
        .expect("scale 读回 specs 失败");
    assert!(specs.len() >= 50, "Spec 规模阈值未达：{} < 50", specs.len());

    let roadmaps = env
        .specs()
        .list_roadmaps(FIX_PROJECT_KEY)
        .expect("scale 读回路线图失败");
    assert!(
        roadmaps.len() >= 7,
        "Roadmap 规模阈值未达：{} < 7",
        roadmaps.len()
    );
    let milestones = roadmaps
        .iter()
        .map(|roadmap| {
            env.specs()
                .list_milestones(&roadmap.id)
                .expect("scale 读回里程碑失败")
                .len()
        })
        .sum::<usize>();
    assert!(milestones >= 14, "里程碑规模阈值未达：{milestones} < 14");

    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let stats = task_stats(
        &conn,
        &TaskStatsInput {
            project_key: FIX_PROJECT_KEY,
            slug: None,
        },
    )
    .expect("scale task_stats 失败");
    assert!(
        stats.total >= 1000,
        "任务规模阈值未达：{} < 1000",
        stats.total
    );
    let completed = stats.by_status.get("completed").copied().unwrap_or(0);
    assert!(
        completed >= 216,
        "结算写径应产生 ≥216 张完成卡：{completed}"
    );
    assert!(
        stats.by_status.get("blocked").copied().unwrap_or(0) >= 36,
        "fix_of 修复卡应阻塞源任务"
    );
    drop(conn);

    let bug_stats = env
        .bugs()
        .bug_stats(&BugStatsInput {
            project_key: FIX_PROJECT_KEY,
            status: &[],
            search: None,
            error_types: &[],
            recurrence_only: None,
        })
        .expect("scale bug_stats 失败");
    let bug_total: u64 = bug_stats.by_status.values().sum();
    assert!(bug_total >= 400, "Bug 规模阈值未达：{bug_total} < 400");
    assert!(
        bug_stats.by_error_type.len() >= 20,
        "错误类型数未达：{} < 20",
        bug_stats.by_error_type.len()
    );
    assert!(
        bug_stats.recurrence.recurrence >= SCALE_CHAINS as u64 - 1,
        "复发链计数异常：{:?}",
        bug_stats.recurrence
    );

    println!(
        "scale 构造耗时：总 {:?}（specs {:?} / tasks {:?} / bugs {:?}）；计数 {:?}；\
         读面：specs {} / roadmaps {} / milestones {} / tasks {} / completed {} / bugs {}",
        build.elapsed,
        build.specs_elapsed,
        build.tasks_elapsed,
        build.bugs_elapsed,
        build.counts,
        specs.len(),
        roadmaps.len(),
        milestones,
        stats.total,
        completed,
        bug_total,
    );
}
