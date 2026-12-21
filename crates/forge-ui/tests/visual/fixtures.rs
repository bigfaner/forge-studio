//! 走查夹具库（studio-shell-common G8）：经生产写径在临时库构造五份 Studio spec
//! 的走查数据（多 Roadmap / 里程碑 / 模块 AC、多 Goal 多 AC、任务链与修复卡、
//! 20+ 错误类型、复发链、证据文件含截图）。
//!
//! 红线：不手工种行、不设测试开关——全部行经 forge-spec / forge-task / forge-project
//! 的内核写径落库；bug 行走宿主 record_bug 写径（bug 内核读面归 studio-read-faces，
//! 沿 bug-tools 先例）。真实共库只读，夹具只打临时库。
//!
//! 消费方式：走查与集成测试经 `#[path]` 引入本模块（`FixtureEnv` 持有独立临时库，
//! 多个夹具可叠加在同一实例上构造复合场景）。
#![cfg(test)]
#![allow(
    dead_code,
    reason = "夹具库为五份 Studio spec 走查页（6.1 / 9.1 等）预置的共用面，未被本任务消费的成员暂留"
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, TimeZone, Utc};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::filter::ListSort as BugListSort;
use forge_project::repos::CloseKind;
use forge_project::service::{
    BugOutcome, BugService, ListBugsInput, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::milestone::CreateMilestoneInput;
use forge_spec::roadmap::CreateRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::audit::AuditActor;
use forge_task::fixchain::{BlockedFixCardInput, create_blocked_fix_card};
use forge_task::list::{
    ListSort as TaskListSort, ListTasksInput, TaskStatsInput, list_tasks, task_stats,
};
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};

#[path = "fixtures/scale.rs"]
pub(crate) mod scale;

pub(crate) const FIX_PROJECT_KEY: &str = "studio-fixtures";
pub(crate) const FIX_PROJECT_KEY_B: &str = "studio-fixtures-b";
pub(crate) const FIX_TASK_CHAIN_SLUG: &str = "fx-chain";
pub(crate) const FIX_TRANSITION_STATES_SLUG: &str = "fx-states";
/// 宽里程碑的子 spec 数 > 左树「每批 5 个」批次，用于「展开更多」走查。
pub(crate) const FIX_WIDE_MILESTONE_SPEC_COUNT: usize = 6;
pub(crate) const FIX_ERROR_TYPES: [&str; 22] = [
    "compile-fail",
    "test-red",
    "lint-fail",
    "io-error",
    "timeout",
    "assertion-mismatch",
    "contract-drift",
    "state-machine-violation",
    "null-deref",
    "off-by-one",
    "race-condition",
    "deadlock",
    "memory-leak",
    "regression-recurrence",
    "config-invalid",
    "permission-denied",
    "path-escape",
    "encoding-mismatch",
    "payload-shape",
    "env-missing",
    "flaky-test",
    "ui-pixel-drift",
];

const FIX_TASK_AC_JSON: &str = r#"["夹具任务验收判据"]"#;
const FIX_TASK_TIERS_JSON: &str = r#"["internal-api"]"#;

fn fx_now() -> DateTime<Utc> {
    *FIX_NOW
}

static FIX_NOW: LazyLock<DateTime<Utc>> = LazyLock::new(|| {
    Utc.with_ymd_and_hms(2026, 1, 15, 8, 0, 0)
        .single()
        .expect("固定时刻非法")
});

struct FixClock;

impl Clock for FixClock {
    fn now(&self) -> DateTime<Utc> {
        fx_now()
    }
}

/// 夹具命令替身：夹具不触达外部命令（resolve 取证等写径不进夹具场景）。
struct FailRunner;

impl CommandRunner for FailRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "fixture runner never runs commands".to_owned(),
        })
    }
}

/// 一个夹具环境 = 一个独立临时库 + 项目根；各夹具构造函数叠加在同一实例上。
/// 规格服务持有共享连接，任务/bug 写径经同一连接落同一临时库。
pub(crate) struct FixtureEnv {
    /// 持住临时根生命周期：Drop 即整库销毁，消费方经它取夹具落盘路径。
    pub(crate) root: tempfile::TempDir,
    specs: SpecService,
    bugs: BugService,
    pub(crate) project_root: PathBuf,
}

impl FixtureEnv {
    pub(crate) fn create() -> Self {
        let root = tempfile::tempdir().expect("临时目录创建失败");
        // 全域迁移建库（规格 / 任务 / 调度 / 项目），四域写径共享同一临时库。
        let conn = forge_compose::open_forge_db(root.path(), &FixClock).expect("临时库建库失败");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let bugs = BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(FixClock));
        let project_root = root.path().join("project");
        std::fs::create_dir_all(&project_root).expect("创建夹具项目根");
        Self {
            root,
            specs,
            bugs,
            project_root,
        }
    }

    pub(crate) fn specs(&self) -> &SpecService {
        &self.specs
    }

    pub(crate) fn bugs(&self) -> &BugService {
        &self.bugs
    }

    pub(crate) fn writer(&self) -> FsDocWriter {
        FsDocWriter {
            project_root: self.project_root.clone(),
        }
    }
}

fn spec_session() -> SessionContext {
    SessionContext {
        reporter_override: Some("fixture-writer <fx@studio>".to_owned()),
        session_id: Some("fx-session".to_owned()),
    }
}

/// 路线图与里程碑夹具：2 Roadmap × 2 里程碑；一个里程碑挂 6 个子 spec（跨批），
/// 另附独立 Spec（无里程碑归属）。里程碑沿状态机流转到待验收。
#[derive(Debug)]
pub(crate) struct MultiRoadmap {
    pub(crate) roadmap_ids: [String; 2],
    pub(crate) milestone_ids: [String; 2],
    pub(crate) wide_milestone_id: String,
    pub(crate) independent_spec_slug: &'static str,
}

pub(crate) fn fx_multi_roadmap(env: &FixtureEnv) -> MultiRoadmap {
    let specs = env.specs();
    let writer = env.writer();
    let mut roadmap_ids = Vec::new();
    for seq in 0..2 {
        let row = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    slug: format!("fx-roadmap-{seq}"),
                    title: format!("走查路线图 {seq}"),
                    brief: Some("夹具路线图".to_owned()),
                    ac_entries: Some(vec![
                        forge_spec::roadmap::AcEntryInput {
                            id: None,
                            criterion: "路线图夹具 AC 一".to_owned(),
                            address: None,
                        },
                        forge_spec::roadmap::AcEntryInput {
                            id: None,
                            criterion: "路线图夹具 AC 二".to_owned(),
                            address: None,
                        },
                    ]),
                },
                fx_now(),
            )
            .expect("夹具建路线图失败");
        roadmap_ids.push(row.id);
    }

    let mut milestone_ids = Vec::new();
    for roadmap_id in &roadmap_ids {
        for seq in 0..2 {
            milestone_ids.push(create_milestone_at_acceptance(specs, roadmap_id, seq));
        }
    }

    let wide_milestone_id = milestone_ids[0].clone();
    let wide_statuses = [
        SpecStatus::Draft,
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::Completed,
    ];
    for (seq, target) in wide_statuses.iter().enumerate() {
        let slug = format!("fx-wide-{seq}");
        create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, &slug, &wide_milestone_id);
        walk_spec(specs, &writer, FIX_PROJECT_KEY, &slug, *target);
    }
    create_spec_with_goals(
        specs,
        &writer,
        FIX_PROJECT_KEY,
        "fx-milestone-spec",
        &milestone_ids[1],
    );
    create_spec_with_goals(
        specs,
        &writer,
        FIX_PROJECT_KEY,
        "fx-second-roadmap-spec",
        &milestone_ids[2],
    );

    let independent_spec_slug = "fx-independent";
    create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, independent_spec_slug, "");

    MultiRoadmap {
        roadmap_ids: [roadmap_ids[0].clone(), roadmap_ids[1].clone()],
        milestone_ids: [milestone_ids[0].clone(), milestone_ids[1].clone()],
        wide_milestone_id,
        independent_spec_slug,
    }
}

/// 建里程碑并流转到待验收。建里程碑按目标边表自动开工（seq 1 / 前序全完成时
/// pending→in_progress），补流转只从现值走向待验收。
fn create_milestone_at_acceptance(specs: &SpecService, roadmap_id: &str, seq: usize) -> String {
    let row = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap_id.to_owned(),
                title: format!("走查里程碑 {seq}"),
                brief: None,
                ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                    id: None,
                    criterion: "里程碑夹具 AC".to_owned(),
                    address: None,
                }]),
            },
            fx_now(),
        )
        .expect("夹具建里程碑失败");
    if row.status == ObjectiveStatus::Pending {
        specs
            .transition_milestone(
                &forge_spec::milestone::TransitionMilestoneInput {
                    milestone_id: row.id.clone(),
                    to: ObjectiveStatus::InProgress,
                    note: Some("夹具里程碑开工".to_owned()),
                    actor: TransitionActor::PluginTool,
                },
                fx_now(),
            )
            .expect("夹具里程碑流转失败");
    }
    specs
        .transition_milestone(
            &forge_spec::milestone::TransitionMilestoneInput {
                milestone_id: row.id.clone(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: Some("夹具流转到待验收".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            fx_now(),
        )
        .expect("夹具里程碑流转失败");
    row.id
}

fn goal_inputs(ac_count: usize) -> Vec<GoalInput> {
    (0..2)
        .map(|goal| GoalInput {
            title: format!("夹具 Goal {goal}"),
            brief: None,
            acs: (0..ac_count)
                .map(|ac| format!("G{goal} 验收条件 {ac}"))
                .collect(),
        })
        .collect()
}

fn create_spec_with_goals(
    specs: &SpecService,
    writer: &FsDocWriter,
    project_key: &str,
    slug: &str,
    milestone_id: &str,
) {
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                title: format!("夹具规格 {slug}"),
                tiers: Some(vec!["ui".to_owned(), "internal-api".to_owned()]),
                goals: goal_inputs(3),
                doc_rel_path: None,
                doc_content: None,
                milestone_id: if milestone_id.is_empty() {
                    None
                } else {
                    Some(milestone_id.to_owned())
                },
            },
            writer,
            fx_now(),
        )
        .expect("夹具建 spec 失败");
}

fn walk_spec(
    specs: &SpecService,
    writer: &FsDocWriter,
    project_key: &str,
    slug: &str,
    to: SpecStatus,
) {
    if to == SpecStatus::Draft {
        return;
    }
    let path = [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
        SpecStatus::Completed,
    ];
    let target = path
        .iter()
        .position(|step| *step == to)
        .expect("夹具规格目标状态不在线性链上");
    for step in &path[..=target] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: project_key.to_owned(),
                    slug: slug.to_owned(),
                    to: *step,
                    note: Some("夹具状态链流转".to_owned()),
                    actor: if *step == SpecStatus::Completed {
                        TransitionActor::Ui
                    } else {
                        TransitionActor::PluginTool
                    },
                },
                writer,
                fx_now(),
            )
            .expect("夹具规格流转失败");
    }
}

/// 模块 AC 夹具：路线图带显式产品 AC（R-AC1 / R-AC2），里程碑 ac_json 携带模块
/// AC（address 指向产品 AC、判据与子 spec AC 判据对齐），子 spec 一份流转到
/// 已完成（模块 AC met=true）其余草稿（met=false）。
#[derive(Debug)]
pub(crate) struct ModuleAcs {
    pub(crate) roadmap_slug: &'static str,
    pub(crate) milestone_id: String,
    pub(crate) spec_slugs: Vec<String>,
}

pub(crate) const FIX_MODULE_AC_CRITERION: &str = "模块夹具对齐判据";

pub(crate) fn fx_module_acs(env: &FixtureEnv) -> ModuleAcs {
    use forge_spec::roadmap::AcEntryInput as RoadmapAcEntry;

    let specs = env.specs();
    let writer = env.writer();
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: "fx-module-rm".to_owned(),
                title: "模块 AC 夹具路线图".to_owned(),
                brief: None,
                ac_entries: Some(vec![
                    RoadmapAcEntry {
                        id: Some("R-AC1".to_owned()),
                        criterion: FIX_MODULE_AC_CRITERION.to_owned(),
                        address: None,
                    },
                    RoadmapAcEntry {
                        id: Some("R-AC2".to_owned()),
                        criterion: "模块夹具未对齐判据".to_owned(),
                        address: None,
                    },
                ]),
            },
            fx_now(),
        )
        .expect("夹具建模块 AC 路线图失败");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "模块 AC 夹具里程碑".to_owned(),
                brief: None,
                ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                    id: Some("M1-AC1".to_owned()),
                    criterion: FIX_MODULE_AC_CRITERION.to_owned(),
                    address: Some("R-AC1".to_owned()),
                }]),
            },
            fx_now(),
        )
        .expect("夹具建模块 AC 里程碑失败");
    let mut spec_slugs = Vec::new();
    for seq in 0..3 {
        let slug = format!("fx-module-{seq}");
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    slug: slug.clone(),
                    title: format!("模块 AC 夹具规格 {seq}"),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec![FIX_MODULE_AC_CRITERION.to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: Some(milestone.id.clone()),
                },
                &writer,
                fx_now(),
            )
            .expect("夹具建模块 AC 子 spec 失败");
        spec_slugs.push(slug);
    }
    walk_spec(
        specs,
        &writer,
        FIX_PROJECT_KEY,
        &spec_slugs[0],
        SpecStatus::Completed,
    );
    ModuleAcs {
        roadmap_slug: "fx-module-rm",
        milestone_id: milestone.id,
        spec_slugs,
    }
}

/// 降级路径夹具：里程碑 ac_json 为空（无模块 AC），透视读面走
/// 「产品 AC 行 → 里程碑卡」降级连线（test-strategy §5）。
#[derive(Debug)]
pub(crate) struct DegradedMilestone {
    pub(crate) roadmap_slug: &'static str,
    pub(crate) milestone_id: String,
    pub(crate) spec_slug: &'static str,
}

pub(crate) fn fx_degraded_milestone(env: &FixtureEnv) -> DegradedMilestone {
    let specs = env.specs();
    let writer = env.writer();
    let roadmap = specs
        .create_roadmap(
            &CreateRoadmapInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: "fx-degraded-rm".to_owned(),
                title: "降级路径夹具路线图".to_owned(),
                brief: None,
                ac_entries: Some(vec![forge_spec::roadmap::AcEntryInput {
                    id: Some("R-AC1".to_owned()),
                    criterion: "降级夹具产品判据".to_owned(),
                    address: None,
                }]),
            },
            fx_now(),
        )
        .expect("夹具建降级路线图失败");
    let milestone = specs
        .create_milestone(
            &CreateMilestoneInput {
                roadmap_id: roadmap.id.clone(),
                title: "降级路径夹具里程碑".to_owned(),
                brief: None,
                ac_entries: None,
            },
            fx_now(),
        )
        .expect("夹具建降级里程碑失败");
    let slug = "fx-degraded-spec";
    create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, slug, &milestone.id);
    DegradedMilestone {
        roadmap_slug: "fx-degraded-rm",
        milestone_id: milestone.id,
        spec_slug: slug,
    }
}

/// 项目切换夹具：两项目各一份 spec（含待裁决聚合所需的流转差异）。
pub(crate) fn fx_two_projects(env: &FixtureEnv) {
    let specs = env.specs();
    let writer = env.writer();
    for (key, slug, target) in [
        (
            FIX_PROJECT_KEY,
            "fx-project-a",
            SpecStatus::AwaitingApproval,
        ),
        (FIX_PROJECT_KEY_B, "fx-project-b", SpecStatus::Approved),
    ] {
        create_spec_with_goals(specs, &writer, key, slug, "");
        walk_spec(specs, &writer, key, slug, target);
    }
}

/// 任务链夹具：前置边链 + 阻塞→修复卡（fix_of）。 lead → mid / side → tail；
/// 修复卡经 fix-chain 等待边阻塞源任务。
#[derive(Debug)]
pub(crate) struct TaskChain {
    pub(crate) container_slug: &'static str,
    pub(crate) task_ids: [String; 4],
    pub(crate) fix_card_task_id: String,
    pub(crate) fix_card_local_id: String,
}

pub(crate) fn fx_task_chain(env: &FixtureEnv) -> TaskChain {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    let no_deps: [&str; 0] = [];
    let lead_dep = ["t-lead"];
    let mid_dep = ["t-mid"];
    let items: [(&str, &str, &[&str]); 4] = [
        ("t-lead", "夹具链头", no_deps.as_slice()),
        ("t-mid", "夹具链中", lead_dep.as_slice()),
        ("t-side", "夹具链侧", lead_dep.as_slice()),
        ("t-tail", "夹具链尾", mid_dep.as_slice()),
    ];
    let tasks: Vec<BatchAddTaskItem<'_>> = items
        .iter()
        .map(|(local_id, title, dep)| BatchAddTaskItem {
            local_id,
            title,
            brief: None,
            acceptance_criteria_json: Some(FIX_TASK_AC_JSON),
            priority: None,
            tiers_json: Some(FIX_TASK_TIERS_JSON),
            scope_json: None,
            context_json: None,
            depends_on: dep,
            before: &[],
        })
        .collect();
    let added = batch_add_tasks(
        &conn,
        &clock,
        &BatchAddTasksInput {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_TASK_CHAIN_SLUG,
            spec_tiers: None,
            tasks: &tasks,
        },
    )
    .expect("夹具批量建卡失败");

    let task_id_of = |local_id: &str| {
        added
            .iter()
            .find(|item| item.local_id == local_id)
            .expect("夹具批量建卡回执缺任务")
            .task_id
            .clone()
    };
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key: FIX_PROJECT_KEY,
            task_id: &task_id_of("t-lead"),
            to_status: TaskStatus::Completed,
            reason: "夹具任务流转",
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转失败");
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key: FIX_PROJECT_KEY,
            task_id: &task_id_of("t-side"),
            to_status: TaskStatus::InProgress,
            reason: "夹具任务流转",
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转失败");

    let fix = create_blocked_fix_card(
        &conn,
        &clock,
        &BlockedFixCardInput {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_TASK_CHAIN_SLUG,
            source_local_id: "t-mid",
            blocked_reason: "夹具受阻：修复卡走查样例",
        },
    )
    .expect("夹具建修复卡失败");

    TaskChain {
        container_slug: FIX_TASK_CHAIN_SLUG,
        task_ids: [
            task_id_of("t-lead"),
            task_id_of("t-mid"),
            task_id_of("t-side"),
            task_id_of("t-tail"),
        ],
        fix_card_task_id: fix.task_id,
        fix_card_local_id: fix.local_id,
    }
}

/// 流转弹窗三态夹具：禁用态（草稿 spec / 待开始任务）、可提交态（待批准 spec /
/// 进行中任务）、受阻卡在场。
pub(crate) fn fx_transition_states(env: &FixtureEnv) {
    let specs = env.specs();
    let writer = env.writer();
    create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, "fx-state-draft", "");
    create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, "fx-state-ready", "");
    walk_spec(
        specs,
        &writer,
        FIX_PROJECT_KEY,
        "fx-state-ready",
        SpecStatus::AwaitingApproval,
    );

    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    let items: [(&str, &str); 3] = [
        ("s-pending", "夹具待开始卡"),
        ("s-active", "夹具进行中卡"),
        ("s-blocked", "夹具受阻卡"),
    ];
    let tasks: Vec<BatchAddTaskItem<'_>> = items
        .iter()
        .map(|(local_id, title)| BatchAddTaskItem {
            local_id,
            title,
            brief: None,
            acceptance_criteria_json: Some(FIX_TASK_AC_JSON),
            priority: None,
            tiers_json: Some(FIX_TASK_TIERS_JSON),
            scope_json: None,
            context_json: None,
            depends_on: &[],
            before: &[],
        })
        .collect();
    let added = batch_add_tasks(
        &conn,
        &clock,
        &BatchAddTasksInput {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_TRANSITION_STATES_SLUG,
            spec_tiers: None,
            tasks: &tasks,
        },
    )
    .expect("夹具流转态建卡失败");
    let task_id_of = |local_id: &str| {
        added
            .iter()
            .find(|item| item.local_id == local_id)
            .expect("夹具流转态建卡回执缺任务")
            .task_id
            .clone()
    };
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key: FIX_PROJECT_KEY,
            task_id: &task_id_of("s-active"),
            to_status: TaskStatus::InProgress,
            reason: "夹具任务流转",
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转失败");
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key: FIX_PROJECT_KEY,
            task_id: &task_id_of("s-blocked"),
            to_status: TaskStatus::Blocked,
            reason: "夹具任务流转",
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转失败");
}

/// 受阻任务夹具：经生产写径建卡并流转到 blocked，供待裁决「受阻 · 待处置」行走查。
/// 返回 task_id（pending_decisions 受阻行的 key）。
pub(crate) fn fx_blocked_task(
    env: &FixtureEnv,
    project_key: &str,
    slug: &str,
    local_id: &str,
    title: &str,
) -> String {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    let added = batch_add_tasks(
        &conn,
        &clock,
        &BatchAddTasksInput {
            project_key,
            slug,
            spec_tiers: None,
            tasks: &[BatchAddTaskItem {
                local_id,
                title,
                brief: None,
                acceptance_criteria_json: Some(FIX_TASK_AC_JSON),
                priority: None,
                tiers_json: Some(FIX_TASK_TIERS_JSON),
                scope_json: None,
                context_json: None,
                depends_on: &[],
                before: &[],
            }],
        },
    )
    .expect("夹具受阻卡建卡失败");
    let task_id = added
        .first()
        .expect("夹具受阻卡建卡回执缺任务")
        .task_id
        .clone();
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key,
            task_id: &task_id,
            to_status: TaskStatus::Blocked,
            reason: "夹具受阻：待裁决走查样例",
        },
        AuditActor::Core,
    )
    .expect("夹具受阻卡流转失败");
    task_id
}

/// 证据文件夹具：真 PNG、损坏 PNG、不存在路径各一，附一份引用它们的 spec 文档。
#[derive(Debug)]
pub(crate) struct DocsFixture {
    pub(crate) spec_slug: &'static str,
    pub(crate) png_path: PathBuf,
    pub(crate) broken_png_path: PathBuf,
    pub(crate) missing_png_path: PathBuf,
}

pub(crate) fn fx_docs(env: &FixtureEnv) -> DocsFixture {
    let evidence_dir = env.project_root.join("evidence");
    std::fs::create_dir_all(&evidence_dir).expect("创建证据目录");
    let png_path = evidence_dir.join("fx-real.png");
    let broken_png_path = evidence_dir.join("fx-broken.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([17, 24, 39, 255]))
        .save(&png_path)
        .expect("写真 PNG 失败");
    std::fs::write(&broken_png_path, b"not-a-png").expect("写损坏 PNG 失败");
    let missing_png_path = evidence_dir.join("fx-missing.png");

    let specs = env.specs();
    let writer = env.writer();
    let slug = "fx-docs";
    let doc = format!(
        "# 夹具证据\n\n![真实截图]({})\n\n![损坏截图]({})\n\n![不存在截图]({})\n",
        png_path.display(),
        broken_png_path.display(),
        missing_png_path.display(),
    );
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "夹具证据文档".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "证据文件".to_owned(),
                    brief: None,
                    acs: vec!["证据含真 PNG、损坏 PNG 与缺失路径".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: Some(doc),
                milestone_id: None,
            },
            &writer,
            fx_now(),
        )
        .expect("夹具建证据文档 spec 失败");

    DocsFixture {
        spec_slug: slug,
        png_path,
        broken_png_path,
        missing_png_path,
    }
}

/// 修订记录夹具：一份 spec 沿全链流转 ≥2 条记录、操作者两型（插件工具 / UI）。
#[derive(Debug)]
pub(crate) struct HistoryFixture {
    pub(crate) spec_slug: &'static str,
    pub(crate) transition_count: usize,
}

pub(crate) fn fx_history(env: &FixtureEnv) -> HistoryFixture {
    let specs = env.specs();
    let writer = env.writer();
    let slug = "fx-history";
    create_spec_with_goals(specs, &writer, FIX_PROJECT_KEY, slug, "");
    walk_spec(specs, &writer, FIX_PROJECT_KEY, slug, SpecStatus::Completed);
    let detail = specs
        .get_spec(FIX_PROJECT_KEY, slug)
        .expect("夹具读 spec 详情失败")
        .expect("夹具 spec 缺失");
    HistoryFixture {
        spec_slug: slug,
        transition_count: detail.transitions.len(),
    }
}

/// 预置 project 行（project 行写径属 studio-read-faces，夹具沿 bug-tools 先例
/// 按允许面预置；bug 写径的宿主校验要求 project 已登记）。
pub(crate) fn seed_project_row(env: &FixtureEnv, project_key: &str) {
    crate::project_seed::seed_project_row(
        env.root.path(),
        &format!("fx-project-{project_key}"),
        project_key,
        "夹具项目",
    );
}

/// 错误类型夹具：22 张 bug、≥20 个互异错误类型，全部经宿主 record_bug 写径。
pub(crate) fn fx_bug_types_20(env: &FixtureEnv) -> Vec<String> {
    seed_project_row(env, FIX_PROJECT_KEY);
    let bugs = env.bugs();
    let session = spec_session();
    FIX_ERROR_TYPES
        .iter()
        .map(|error_type| {
            bugs.record_bug(
                &RecordBugInput {
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    summary: format!("夹具缺陷：{error_type}"),
                    bug_desc: "夹具缺陷描述（经生产写径构造）".to_owned(),
                    trigger_desc: "夹具触发条件".to_owned(),
                    expected: "夹具预期行为".to_owned(),
                    actual: "夹具实际行为".to_owned(),
                    suspected: Some("crates/forge-ui/src/main.rs".to_owned()),
                    error_type: Some((*error_type).to_owned()),
                    recurrence_of: None,
                    source_task_id: None,
                    container_slug: None,
                },
                &session,
            )
            .expect("夹具 record_bug 失败")
            .card
            .row
            .id
        })
        .collect()
}

/// 复发链夹具：root → 复发 → 再复发（recurrence_of 逐级指向），链长 3。
#[derive(Debug)]
pub(crate) struct RecurrenceChain {
    pub(crate) bug_ids: [String; 3],
}

pub(crate) fn fx_recurrence_chain(env: &FixtureEnv) -> RecurrenceChain {
    seed_project_row(env, FIX_PROJECT_KEY);
    let bugs = env.bugs();
    let session = spec_session();
    let mut ids = Vec::new();
    for seq in 0..3 {
        let card = bugs
            .record_bug(
                &RecordBugInput {
                    project_key: FIX_PROJECT_KEY.to_owned(),
                    summary: format!("夹具复发链第 {seq} 环"),
                    bug_desc: "夹具复发缺陷描述".to_owned(),
                    trigger_desc: "夹具复发触发条件".to_owned(),
                    expected: "夹具复发预期".to_owned(),
                    actual: "夹具复发实际".to_owned(),
                    suspected: None,
                    error_type: Some("regression-recurrence".to_owned()),
                    recurrence_of: ids.last().cloned(),
                    source_task_id: None,
                    container_slug: None,
                },
                &session,
            )
            .expect("夹具复发链 record_bug 失败");
        ids.push(card.card.row.id);
    }
    let bug_ids = [ids[0].clone(), ids[1].clone(), ids[2].clone()];
    RecurrenceChain { bug_ids }
}

/// 夹具读面帮手：容器任务统计。
pub(crate) fn stats_of(env: &FixtureEnv, slug: &str) -> forge_task::list::TaskStats {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    task_stats(
        &conn,
        &TaskStatsInput {
            project_key: FIX_PROJECT_KEY,
            slug: Some(slug),
        },
    )
    .expect("夹具 task_stats 失败")
}

/// 夹具读面帮手：容器任务卡。
pub(crate) fn tasks_of(env: &FixtureEnv, slug: &str) -> Vec<forge_task::list::TaskCard> {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    list_tasks(
        &conn,
        &ListTasksInput {
            project_key: FIX_PROJECT_KEY,
            slug: Some(slug),
            status_filter: &[],
            search: None,
            sort: TaskListSort::Active,
        },
    )
    .expect("夹具 list_tasks 失败")
}

/// 夹具读面帮手：项目 bug 清单。
pub(crate) fn bugs_of(env: &FixtureEnv, project_key: &str) -> forge_project::filter::BugListPage {
    env.bugs()
        .list_bugs(&ListBugsInput {
            project_key,
            status: &[],
            search: None,
            error_types: &[],
            recurrence_only: None,
            sort: BugListSort::Active,
            offset: 0,
            limit: None,
        })
        .expect("夹具 list_bugs 失败")
}

/// 筛选条夹具：四状态 × 多类型 × 复发链，全部经宿主 record_bug / resolve_bug 写径。
/// 布局：clippy×3、io-error×2、race-condition 链（根 + 1 环）、test-red ×1 全 open（8 条）；
/// ui-pixel-drift 已修复、timeout 无法复现、config-invalid 已关闭。共 11 条。
#[derive(Debug)]
pub(crate) struct BugFilters {
    pub(crate) total: u64,
    pub(crate) open_total: u64,
    pub(crate) recurrence: u64,
    pub(crate) by_type: BTreeMap<String, u64>,
}

pub(crate) fn fx_bug_filters(bugs: &BugService) -> BugFilters {
    let session = spec_session();
    let record = |bugs: &BugService, error_type: &str, recurrence_of: Option<&str>| {
        bugs.record_bug(
            &RecordBugInput {
                project_key: String::new(),
                summary: format!("筛选夹具缺陷：{error_type}"),
                bug_desc: "筛选夹具缺陷描述（经生产写径构造）".to_owned(),
                trigger_desc: "筛选夹具触发条件".to_owned(),
                expected: "筛选夹具预期行为".to_owned(),
                actual: "筛选夹具实际行为".to_owned(),
                suspected: None,
                error_type: Some(error_type.to_owned()),
                recurrence_of: recurrence_of.map(str::to_owned),
                source_task_id: None,
                container_slug: None,
            },
            &session,
        )
        .expect("筛选夹具 record_bug 失败")
        .card
        .row
        .id
    };
    let resolve = |bugs: &BugService, bug_id: &str, outcome: BugOutcome| {
        let (commit_hash, fix_approach, unresolved_reason, close_kind, close_reason) = match outcome
        {
            BugOutcome::Fixed => (
                Some("a".repeat(40)),
                Some("筛选夹具修复方案".to_owned()),
                None,
                None,
                None,
            ),
            BugOutcome::Unresolved => (None, None, Some("筛选夹具无法复现".to_owned()), None, None),
            BugOutcome::Closed => (
                None,
                None,
                None,
                Some(CloseKind::NotABug),
                Some("筛选夹具误报关闭".to_owned()),
            ),
        };
        bugs.resolve_bug(
            &ResolveBugInput {
                project_key: String::new(),
                bug_id: bug_id.to_owned(),
                outcome,
                commit_hash,
                fix_approach,
                unresolved_reason,
                close_kind,
                close_reason,
                duplicate_of: None,
            },
            &session,
        )
        .expect("筛选夹具 resolve_bug 失败");
    };
    for _ in 0..3 {
        record(bugs, "clippy", None);
    }
    for _ in 0..2 {
        record(bugs, "io-error", None);
    }
    let fixed = record(bugs, "ui-pixel-drift", None);
    resolve(bugs, &fixed, BugOutcome::Fixed);
    let unresolved = record(bugs, "timeout", None);
    resolve(bugs, &unresolved, BugOutcome::Unresolved);
    let closed = record(bugs, "config-invalid", None);
    resolve(bugs, &closed, BugOutcome::Closed);
    let root = record(bugs, "race-condition", None);
    record(bugs, "race-condition", Some(&root));
    record(bugs, "test-red", None);
    BugFilters {
        total: 11,
        open_total: 8,
        recurrence: 1,
        by_type: BTreeMap::from([
            ("clippy".to_owned(), 3),
            ("config-invalid".to_owned(), 1),
            ("io-error".to_owned(), 2),
            ("race-condition".to_owned(), 2),
            ("test-red".to_owned(), 1),
            ("timeout".to_owned(), 1),
            ("ui-pixel-drift".to_owned(), 1),
        ]),
    }
}

/// 全表分页夹具（ui-usage §1.2 表体）：≥12 条保证 ≥2 页——12 条 open（部分带首发任务
/// / 疑似位置）+ 复发链一根一环 + 1 条已修复带提交哈希（闭环沉底）。共 15 条。
#[derive(Debug)]
pub(crate) struct BugTable {
    pub(crate) total: u64,
}

pub(crate) fn fx_bug_table(bugs: &BugService) -> BugTable {
    let session = spec_session();
    let record = |bugs: &BugService,
                  summary: String,
                  error_type: &str,
                  suspected: Option<String>,
                  source_task_id: Option<String>,
                  recurrence_of: Option<String>| {
        bugs.record_bug(
            &RecordBugInput {
                project_key: String::new(),
                summary,
                bug_desc: "全表夹具缺陷描述（经生产写径构造）".to_owned(),
                trigger_desc: "全表夹具触发条件".to_owned(),
                expected: "全表夹具预期行为".to_owned(),
                actual: "全表夹具实际行为".to_owned(),
                suspected,
                error_type: Some(error_type.to_owned()),
                recurrence_of,
                source_task_id,
                container_slug: None,
            },
            &session,
        )
        .expect("全表夹具 record_bug 失败")
        .card
        .row
        .id
    };
    for seq in 0..12 {
        let first = seq == 0;
        record(
            bugs,
            format!("全表夹具缺陷 {seq:02}"),
            "clippy",
            Some("crates/forge-ui/src/pages/project/ledger.rs".to_owned()),
            first.then(|| "studio-project-ledger/2.4".to_owned()),
            None,
        );
    }
    let root = record(
        bugs,
        "全表夹具链根".to_owned(),
        "race-condition",
        None,
        None,
        None,
    );
    record(
        bugs,
        "全表夹具复发一环".to_owned(),
        "race-condition",
        None,
        None,
        Some(root),
    );
    let fixed = record(
        bugs,
        "全表夹具已修复".to_owned(),
        "ui-pixel-drift",
        None,
        None,
        None,
    );
    bugs.resolve_bug(
        &ResolveBugInput {
            project_key: String::new(),
            bug_id: fixed,
            outcome: BugOutcome::Fixed,
            commit_hash: Some("9f2c1ab77c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f".to_owned()),
            fix_approach: Some("全表夹具修复方案".to_owned()),
            unresolved_reason: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
        },
        &session,
    )
    .expect("全表夹具 resolve_bug 失败");
    BugTable { total: 15 }
}
