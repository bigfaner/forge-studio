//! 真实规模造数器（studio-shell-common 8.2）：经生产写径在临时库构造
//! ≥7 Roadmap（含里程碑与 AC）/ ≥50 Spec / ≥1000 任务（依赖边、结算、fix_of
//! 修复卡）/ ≥400 Bug（20+ 错误类型、复发链）。
//!
//! 与小规模走查夹具共享写径封装、不共享数据；全部行走 create_spec /
//! create_roadmap / create_milestone / add_tasks / submit / fix_of /
//! record_bug(recurrence_of)，禁手工种行。真实共库只读，只打临时库。
//!
//! `#[ignore]` 消费：6.1 wire-scale 与 9.1 scale 场景直接调用，不临时改夹具。

use std::time::{Duration, Instant};

use forge_project::service::RecordBugInput;
use forge_spec::machines::SpecStatus;
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::{AcEntryInput as RoadmapAcEntry, CreateRoadmapInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::fixchain::{BlockedFixCardInput, create_blocked_fix_card, run_restore_hook};
use forge_task::machines::TaskStatus;
use forge_task::submit::{SubmitInput, SubmitResult, submit};
use forge_task::transition::{TransitionInput, transition_human};

use super::{
    FIX_ERROR_TYPES, FIX_PROJECT_KEY, FixClock, FixtureEnv, create_spec_with_goals, fx_now,
    seed_project_row, spec_session, walk_spec,
};

pub(crate) const SCALE_ROADMAPS: usize = 7;
pub(crate) const SCALE_MILESTONES_PER_ROADMAP: usize = 2;
pub(crate) const SCALE_SPECS_PER_MILESTONE: usize = 2;
pub(crate) const SCALE_STANDALONE_SPECS: usize = 24;
pub(crate) const SCALE_TASK_CONTAINERS: usize = 18;
pub(crate) const SCALE_TASKS_PER_CONTAINER: usize = 60;
pub(crate) const SCALE_SETTLED_PER_CONTAINER: usize = 12;
pub(crate) const SCALE_FIX_CARDS_PER_CONTAINER: usize = 3;
pub(crate) const SCALE_BUG_ROUNDS: usize = 18;
pub(crate) const SCALE_CHAINS: usize = 2;
pub(crate) const SCALE_CHAIN_LENGTH: usize = 12;

const SCALE_TASK_AC_JSON: &str = r#"["scale 任务验收判据"]"#;
const SCALE_TASK_TIERS_JSON: &str = r#"["docs"]"#;
const SCALE_TASK_AC_RESULTS_JSON: &str = r#"[{"criterion":"scale 任务验收判据","met":true}]"#;

#[derive(Debug, Clone, Copy)]
pub(crate) struct ScaleCounts {
    pub roadmaps: usize,
    pub milestones: usize,
    pub specs: usize,
    pub tasks: usize,
    pub settlements: usize,
    pub fix_cards: usize,
    pub bugs: usize,
    pub recurrence_chains: usize,
}

#[derive(Debug)]
pub(crate) struct ScaleBuild {
    pub counts: ScaleCounts,
    pub elapsed: Duration,
    pub specs_elapsed: Duration,
    pub tasks_elapsed: Duration,
    pub bugs_elapsed: Duration,
}

pub(crate) fn fx_scale_real(env: &FixtureEnv) -> ScaleBuild {
    fx_scale(env, 1)
}

pub(crate) fn fx_scale(env: &FixtureEnv, factor: usize) -> ScaleBuild {
    let started = Instant::now();
    let specs_elapsed = build_specs(env, factor);
    let tasks_elapsed = build_tasks(env, factor);
    let bugs_elapsed = build_bugs(env, factor);
    let containers = SCALE_TASK_CONTAINERS * factor;
    let build = ScaleBuild {
        counts: ScaleCounts {
            roadmaps: SCALE_ROADMAPS * factor,
            milestones: SCALE_ROADMAPS * SCALE_MILESTONES_PER_ROADMAP * factor,
            specs: SCALE_ROADMAPS * SCALE_MILESTONES_PER_ROADMAP * SCALE_SPECS_PER_MILESTONE
                + SCALE_STANDALONE_SPECS,
            tasks: containers * (SCALE_TASKS_PER_CONTAINER + SCALE_FIX_CARDS_PER_CONTAINER),
            settlements: containers * (SCALE_SETTLED_PER_CONTAINER + 1),
            fix_cards: containers * SCALE_FIX_CARDS_PER_CONTAINER,
            bugs: SCALE_BUG_ROUNDS * FIX_ERROR_TYPES.len() * factor
                + SCALE_CHAINS * SCALE_CHAIN_LENGTH * factor,
            recurrence_chains: SCALE_CHAINS * factor,
        },
        elapsed: started.elapsed(),
        specs_elapsed,
        tasks_elapsed,
        bugs_elapsed,
    };
    assert_plan_reaches_thresholds(&build.counts);
    build
}

fn assert_plan_reaches_thresholds(counts: &ScaleCounts) {
    assert!(
        counts.roadmaps >= 7 && counts.specs >= 50 && counts.tasks >= 1000 && counts.bugs >= 400,
        "scale 计划未达规模阈值：{counts:?}"
    );
}

fn build_specs(env: &FixtureEnv, factor: usize) -> Duration {
    let started = Instant::now();
    let specs = env.specs();
    let writer = env.writer();
    let walk_targets = [
        SpecStatus::Completed,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::InProgress,
        SpecStatus::Approved,
        SpecStatus::AwaitingApproval,
        SpecStatus::Draft,
    ];
    let mut spec_seq = 0usize;
    for roadmap_seq in 0..SCALE_ROADMAPS * factor {
        let roadmap_slug = format!("scale-roadmap-{roadmap_seq}");
        let roadmap = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    slug: roadmap_slug.clone(),
                    title: format!("规模路线图 {roadmap_seq}"),
                    brief: Some("scale 造数路线图".to_owned()),
                    ac_entries: Some(vec![
                        RoadmapAcEntry {
                            id: None,
                            criterion: format!("{roadmap_slug} 路线图 AC 一"),
                            address: None,
                        },
                        RoadmapAcEntry {
                            id: None,
                            criterion: format!("{roadmap_slug} 路线图 AC 二"),
                            address: None,
                        },
                    ]),
                },
                fx_now(),
            )
            .expect("scale 建路线图失败");
        for milestone_seq in 0..SCALE_MILESTONES_PER_ROADMAP {
            let milestone = specs
                .create_milestone(
                    &CreateMilestoneInput {
                        roadmap_id: roadmap.id.clone(),
                        title: format!("规模里程碑 {roadmap_seq}-{milestone_seq}"),
                        brief: None,
                        ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                            id: None,
                            criterion: format!("{roadmap_slug} 里程碑模块 AC"),
                            address: None,
                        }]),
                    },
                    fx_now(),
                )
                .expect("scale 建里程碑失败");
            for _ in 0..SCALE_SPECS_PER_MILESTONE {
                let spec_slug = format!("scale-spec-{spec_seq}");
                spec_seq += 1;
                create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, &spec_slug, &milestone.id);
                walk_spec(
                    specs,
                    &writer,
                    FIX_PROJECT_KEY,
                    &spec_slug,
                    walk_targets[spec_seq % walk_targets.len()],
                );
            }
        }
    }
    for _ in 0..SCALE_STANDALONE_SPECS {
        let spec_slug = format!("scale-spec-{spec_seq}");
        spec_seq += 1;
        create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, &spec_slug, "");
        walk_spec(
            specs,
            &writer,
            FIX_PROJECT_KEY,
            &spec_slug,
            walk_targets[spec_seq % walk_targets.len()],
        );
    }
    started.elapsed()
}

fn build_tasks(env: &FixtureEnv, factor: usize) -> Duration {
    let started = Instant::now();
    let clock = FixClock;
    let settle = |slug: &str, task_id: &str, local_id: &str| {
        let shared = env.specs().shared_conn();
        let mut conn = shared.lock().expect("夹具连接锁中毒");
        transition_human(
            &conn,
            &clock,
            &TransitionInput {
                project_key: FIX_PROJECT_KEY,
                task_id,
                to_status: TaskStatus::InProgress,
                reason: "scale 任务领取",
            },
            AuditActor::Core,
        )
        .expect("scale 任务领取失败");
        submit(
            &mut conn,
            &clock,
            &SubmitInput {
                project_key: FIX_PROJECT_KEY,
                slug,
                local_id,
                result: SubmitResult::Success,
                summary: Some("scale 任务结算"),
                blocked: None,
                ac_results_json: Some(SCALE_TASK_AC_RESULTS_JSON),
                commit_hash: None,
                files: None,
                file_groups: None,
                gates: None,
                evidence: None,
                evidence_debt: None,
                checkout_root: None,
                session_id: None,
                key_decisions: &[],
                notes: None,
            },
        )
        .expect("scale 任务结算失败");
    };
    for container_seq in 0..SCALE_TASK_CONTAINERS * factor {
        let slug = format!("scale-tasks-{container_seq}");
        let task_ids = add_scale_task_chain(env, &clock, &slug);
        for task_seq in 0..SCALE_SETTLED_PER_CONTAINER {
            let local_id = format!("t{task_seq}");
            settle(&slug, &task_ids[&local_id], &local_id);
        }
        mark_scale_tasks_in_progress(env, &clock, &task_ids);
        build_scale_fix_cards(env, &clock, &slug, &settle);
    }
    started.elapsed()
}

fn add_scale_task_chain(
    env: &FixtureEnv,
    clock: &dyn forge_task::Clock,
    slug: &str,
) -> std::collections::HashMap<String, String> {
    let shared = env.specs().shared_conn();
    let local_ids: Vec<String> = (0..SCALE_TASKS_PER_CONTAINER)
        .map(|task_seq| format!("t{task_seq}"))
        .collect();
    let titles: Vec<String> = local_ids
        .iter()
        .map(|local_id| format!("scale 任务 {slug} {local_id}"))
        .collect();
    let deps: Vec<Vec<&str>> = (0..SCALE_TASKS_PER_CONTAINER)
        .map(|task_seq| {
            if task_seq == 0 {
                Vec::new()
            } else {
                vec![local_ids[task_seq - 1].as_str()]
            }
        })
        .collect();
    let items: Vec<BatchAddTaskItem<'_>> = (0..SCALE_TASKS_PER_CONTAINER)
        .map(|task_seq| BatchAddTaskItem {
            local_id: &local_ids[task_seq],
            title: &titles[task_seq],
            brief: None,
            acceptance_criteria_json: Some(SCALE_TASK_AC_JSON),
            priority: None,
            tiers_json: Some(SCALE_TASK_TIERS_JSON),
            scope_json: None,
            context_json: None,
            depends_on: deps[task_seq].as_slice(),
            before: &[],
        })
        .collect();
    let conn = shared.lock().expect("夹具连接锁中毒");
    batch_add_tasks(
        &conn,
        clock,
        &BatchAddTasksInput {
            project_key: FIX_PROJECT_KEY,
            slug,
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("scale 批量建卡失败")
    .into_iter()
    .map(|item| (item.local_id, item.task_id))
    .collect()
}

fn mark_scale_tasks_in_progress(
    env: &FixtureEnv,
    clock: &dyn forge_task::Clock,
    task_ids: &std::collections::HashMap<String, String>,
) {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    for task_seq in SCALE_SETTLED_PER_CONTAINER..SCALE_SETTLED_PER_CONTAINER + 5 {
        transition_human(
            &conn,
            clock,
            &TransitionInput {
                project_key: FIX_PROJECT_KEY,
                task_id: &task_ids[&format!("t{task_seq}")],
                to_status: TaskStatus::InProgress,
                reason: "scale 任务流转",
            },
            AuditActor::Core,
        )
        .expect("scale 任务流转失败");
    }
}

fn build_scale_fix_cards(
    env: &FixtureEnv,
    clock: &dyn forge_task::Clock,
    slug: &str,
    settle: &dyn Fn(&str, &str, &str),
) {
    let shared = env.specs().shared_conn();
    for fix_seq in 0..SCALE_FIX_CARDS_PER_CONTAINER {
        let source_local_id = format!("t{}", SCALE_SETTLED_PER_CONTAINER + 5 + fix_seq);
        let fix = {
            let conn = shared.lock().expect("夹具连接锁中毒");
            create_blocked_fix_card(
                &conn,
                clock,
                &BlockedFixCardInput {
                    project_key: FIX_PROJECT_KEY,
                    slug,
                    source_local_id: &source_local_id,
                    blocked_reason: "scale 受阻：修复卡造数",
                },
            )
            .expect("scale 建修复卡失败")
        };
        if fix_seq == 0 {
            settle(slug, &fix.task_id, &fix.local_id);
            let conn = shared.lock().expect("夹具连接锁中毒");
            run_restore_hook(&conn, clock, &fix.task_id).expect("scale 修好恢复失败");
        }
    }
}

fn build_bugs(env: &FixtureEnv, factor: usize) -> Duration {
    let started = Instant::now();
    seed_project_row(env, FIX_PROJECT_KEY);
    let bugs = env.bugs();
    let session = spec_session();
    for round in 0..SCALE_BUG_ROUNDS * factor {
        for error_type in FIX_ERROR_TYPES {
            bugs.record_bug(
                &RecordBugInput {
                    branch: None,
                    commit_hash: None,
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    summary: format!("scale 缺陷 r{round}：{error_type}"),
                    bug_desc: "scale 缺陷描述（经生产写径构造）".to_owned(),
                    trigger_desc: "scale 触发条件".to_owned(),
                    expected: "scale 预期行为".to_owned(),
                    actual: "scale 实际行为".to_owned(),
                    suspected: Some("crates/forge-ui/src/main.rs".to_owned()),
                    error_type: Some((*error_type).to_owned()),
                    recurrence_of: None,
                    source_task_id: None,
                    container_slug: None,
                },
                &session,
            )
            .expect("scale record_bug 失败");
        }
    }
    for chain_seq in 0..SCALE_CHAINS * factor {
        let mut recurrence_of = None;
        for link in 0..SCALE_CHAIN_LENGTH {
            let card = bugs
                .record_bug(
                    &RecordBugInput {
                        branch: None,
                        commit_hash: None,
                        project_key: FIX_PROJECT_KEY.to_owned(),
                        summary: format!("scale 复发链 {chain_seq} 第 {link} 环"),
                        bug_desc: "scale 复发缺陷描述".to_owned(),
                        trigger_desc: "scale 复发触发条件".to_owned(),
                        expected: "scale 复发预期".to_owned(),
                        actual: "scale 复发实际".to_owned(),
                        suspected: None,
                        error_type: Some("regression-recurrence".to_owned()),
                        recurrence_of: recurrence_of.clone(),
                        source_task_id: None,
                        container_slug: None,
                    },
                    &session,
                )
                .expect("scale 复发链 record_bug 失败");
            recurrence_of = Some(card.card.row.id);
        }
    }
    started.elapsed()
}
