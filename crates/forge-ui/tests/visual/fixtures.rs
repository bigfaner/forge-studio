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
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use chrono::{DateTime, TimeZone, Utc};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::CloseKind;
use forge_project::filter::ListSort as BugListSort;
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

/// 长 command 夹具（bug-paydown-3/4.4）：超过旧 660px 详情容器宽的执行命令，
/// 供 hooks 走查断言单行不折行。
pub(crate) const FIX_HOOKS_LONG_COMMAND: &str = "forge mcp serve --home forge-walkthrough-home --listen 127.0.0.1:8249 --transport streamable-http --header Authorization:Bearer fx-walkthrough-token-000000000000 --log-level debug --log-file forge-mcp-walkthrough.log --allow-agent claude-code --allow-agent codex --allow-agent gemini --workspace-tag bug-paydown-3-4-4";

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
        _cwd: Option<&Path>,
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

/// 全表分页夹具（ui-usage §1.2 表体）：≥31 条保证默认每页 30 仍 ≥2 页——28 条 open
/// （部分带首发任务 / 疑似位置）+ 复发链一根一环 + 1 条已修复带提交哈希（闭环沉底）。
/// 共 31 条。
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
    for seq in 0..28 {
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
    BugTable { total: 31 }
}

// ---- studio-spec-detail 1.3：多 Goal Spec / 结算 / DAG 夹具 ----

use forge_task::checkpoints::{
    AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint,
};
use forge_task::claim::{ClaimInput, claim as claim_task};
use forge_task::submit::{
    BlockedInfo, EvidenceDebt, RuntimeEvidence, SettlementGates, SubmitInput, SubmitResult, submit,
};

pub(crate) const FIX_MULTIGOAL_SLUG: &str = "fx-multigoal";
pub(crate) const FIX_SETTLE_SLUG: &str = "fx-settlements";
pub(crate) const FIX_DAG_SLUG: &str = "fx-dag";
pub(crate) const MG_AC_DUAL: &str = "多目标夹具：双任务命中 AC";
pub(crate) const MG_AC_ZERO: &str = "多目标夹具：零命中 AC";
pub(crate) const MG_AC_SINGLE: &str = "多目标夹具：单任务命中 AC";
pub(crate) const MG_AC_UNSETTLED: &str = "多目标夹具：无结算命中 AC";
pub(crate) const ST_AC_NINE: &str = "结算夹具：九段任务 AC";
pub(crate) const ST_AC_DEBT: &str = "结算夹具：欠账任务 AC";
/// 结算真机证据产物：相对检出根的路径，submit 结算门按盘面存在性核验。
pub(crate) const ST_PNG_REL: &str = "evidence/fx-settle-real.png";
/// 欠账申报的旅程规格文件：结算门三按 `.spec.ts` 后缀与 slug 段核验。
pub(crate) const ST_DEBT_SPEC: &str = "fx-settlements/journey.spec.ts";

/// 批量建卡入参：空缺字段取夹具缺省（判据与档位必须非空，chore 档无结算门）。
struct FixTask<'a> {
    local_id: &'a str,
    title: &'a str,
    brief: Option<&'a str>,
    ac_json: Option<&'a str>,
    tiers_json: Option<&'a str>,
    scope_json: Option<&'a str>,
    context_json: Option<&'a str>,
    depends_on: &'a [&'a str],
}

impl<'a> FixTask<'a> {
    fn plain(local_id: &'a str, title: &'a str) -> Self {
        Self {
            local_id,
            title,
            brief: None,
            ac_json: Some(FIX_TASK_AC_JSON),
            tiers_json: Some(r#"["chore"]"#),
            scope_json: None,
            context_json: None,
            depends_on: &[],
        }
    }
}

/// 经生产写径 `batch_add_tasks` 建卡，回执按 `(local_id, task_id)` 返回。
fn batch_add_fixture(
    env: &FixtureEnv,
    project_key: &str,
    slug: &str,
    tasks: &[FixTask<'_>],
) -> Vec<(String, String)> {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    let items: Vec<BatchAddTaskItem<'_>> = tasks
        .iter()
        .map(|task| BatchAddTaskItem {
            local_id: task.local_id,
            title: task.title,
            brief: task.brief,
            acceptance_criteria_json: task.ac_json,
            priority: None,
            tiers_json: task.tiers_json,
            scope_json: task.scope_json,
            context_json: task.context_json,
            depends_on: task.depends_on,
            before: &[],
        })
        .collect();
    let added = batch_add_tasks(
        &conn,
        &clock,
        &BatchAddTasksInput {
            project_key,
            slug,
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("夹具批量建卡失败");
    added
        .into_iter()
        .map(|item| (item.local_id, item.task_id))
        .collect()
}

fn task_id_of(added: &[(String, String)], local_id: &str) -> String {
    added
        .iter()
        .find(|(added_local, _)| added_local == local_id)
        .expect("夹具建卡回执缺任务")
        .1
        .clone()
}

/// 领取写径：pending → in_progress，落会话挂接（task_session_links）。
fn claim_fixture(
    env: &FixtureEnv,
    project_key: &str,
    slug: &str,
    local_id: &str,
    session_id: &str,
) {
    let shared = env.specs().shared_conn();
    let mut conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    claim_task(
        &mut conn,
        &clock,
        &ClaimInput {
            project_key,
            slug,
            local_id: Some(local_id),
            session_id,
            predicate: None,
        },
    )
    .expect("夹具领取失败");
}

/// 人工流转写径（transition_human），用于无需会话挂接的状态铺设。
fn flow_fixture(env: &FixtureEnv, project_key: &str, task_id: &str, to: TaskStatus, reason: &str) {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    transition_human(
        &conn,
        &clock,
        &TransitionInput {
            project_key,
            task_id,
            to_status: to,
            reason,
        },
        AuditActor::Core,
    )
    .expect("夹具任务流转失败");
}

/// 结算写径入参：success 时统一 gates 全绿；blocked 时 payload 即受阻原因。
struct SettleArgs<'a> {
    project_key: &'a str,
    slug: &'a str,
    local_id: &'a str,
    result: SubmitResult,
    payload: &'a str,
    ac_results_json: Option<&'a str>,
    commit_hash: Option<&'a str>,
    session_id: Option<&'a str>,
    evidence: Option<RuntimeEvidence<'a>>,
    debt: Option<EvidenceDebt<'a>>,
    checkout_root: Option<&'a str>,
}

/// 经生产写径 `forge_task::submit` 结算（success 携 gates 全绿）。
fn submit_settlement(env: &FixtureEnv, args: SettleArgs<'_>) {
    let shared = env.specs().shared_conn();
    let mut conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    let (summary, blocked) = match args.result {
        SubmitResult::Success => (Some(args.payload), None),
        SubmitResult::Blocked => (
            None,
            Some(BlockedInfo {
                reason: args.payload,
                kind: None,
                recurrence_of: None,
            }),
        ),
    };
    let gates = (args.result == SubmitResult::Success).then_some(SettlementGates {
        compile: Some(true),
        fmt: Some(true),
        lint: Some(true),
        test: Some(true),
        coverage: None,
    });
    submit(
        &mut conn,
        &clock,
        &SubmitInput {
            project_key: args.project_key,
            slug: args.slug,
            local_id: args.local_id,
            result: args.result,
            summary,
            blocked,
            ac_results_json: args.ac_results_json,
            commit_hash: args.commit_hash,
            files: None,
            file_groups: None,
            gates,
            evidence: args.evidence,
            evidence_debt: args.debt,
            checkout_root: args.checkout_root,
            session_id: args.session_id,
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("夹具结算失败");
}

/// 检查点写径：append_checkpoint 落一行 first-pass-complete（右栏指标数据源）。
fn append_first_pass_checkpoint(
    env: &FixtureEnv,
    project_key: &str,
    slug: &str,
    snapshots: CheckpointSnapshots,
) {
    let shared = env.specs().shared_conn();
    let conn = shared.lock().expect("夹具连接锁中毒");
    let clock = FixClock;
    append_checkpoint(
        &conn,
        &clock,
        &AppendCheckpointInput {
            project_key,
            slug,
            mark: CheckpointMark::FirstPassComplete,
            wave_seq: None,
            base_commit_hash: "fx-base-commit",
            snapshots,
        },
    )
    .expect("夹具检查点写入失败");
}

fn create_multigoal_spec(env: &FixtureEnv) {
    let slug = FIX_MULTIGOAL_SLUG;
    env.specs()
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "夹具多目标规格".to_owned(),
                tiers: Some(vec!["ui".to_owned(), "internal-api".to_owned()]),
                goals: vec![
                    GoalInput {
                        title: "多目标 Goal 零".to_owned(),
                        brief: None,
                        acs: vec![MG_AC_DUAL.to_owned(), MG_AC_ZERO.to_owned()],
                    },
                    GoalInput {
                        title: "多目标 Goal 一".to_owned(),
                        brief: None,
                        acs: vec![MG_AC_SINGLE.to_owned(), MG_AC_UNSETTLED.to_owned()],
                    },
                ],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &env.writer(),
            fx_now(),
        )
        .expect("夹具多目标 spec 建档失败");
}

/// 命中任务结算：claim → submit success（关联 AC met、gates 全绿、带提交哈希）。
fn settle_multigoal_hit(env: &FixtureEnv, local_id: &str, criterion: &str, commit: &str) {
    let session = "fx-mg-session";
    let ac_results = format!(r#"[{{"criterion":"{criterion}","met":true}}]"#);
    claim_fixture(env, FIX_PROJECT_KEY, FIX_MULTIGOAL_SLUG, local_id, session);
    submit_settlement(
        env,
        SettleArgs {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_MULTIGOAL_SLUG,
            local_id,
            result: SubmitResult::Success,
            payload: "多目标夹具命中结算",
            ac_results_json: Some(&ac_results),
            commit_hash: Some(commit),
            session_id: Some(session),
            evidence: None,
            debt: None,
            checkout_root: None,
        },
    );
}

/// 登记带 container_slug 的 Bug 挂到夹具 Spec（Bug 卡有值）。
fn record_multigoal_bug(env: &FixtureEnv) -> String {
    env.bugs()
        .record_bug(
            &RecordBugInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                summary: "夹具缺陷：挂接多目标规格".to_owned(),
                bug_desc: "夹具带 container_slug 的缺陷描述（经生产写径构造）".to_owned(),
                trigger_desc: "夹具触发条件".to_owned(),
                expected: "夹具预期行为".to_owned(),
                actual: "夹具实际行为".to_owned(),
                suspected: Some("crates/forge-ui/src/pages/project/spec_detail.rs".to_owned()),
                error_type: Some("contract-drift".to_owned()),
                recurrence_of: None,
                source_task_id: None,
                container_slug: Some(FIX_MULTIGOAL_SLUG.to_owned()),
            },
            &spec_session(),
        )
        .expect("夹具挂接 bug record 失败")
        .card
        .row
        .id
}

/// 多 Goal 多 AC 夹具：AC↔多任务命中（含零命中 AC）、经 append_checkpoint 落一行
/// 检查点，Spec 置 awaiting_acceptance（页头「打回 / 验收通过」）；另登记带
/// container_slug 的 Bug 挂到本夹具 Spec。
#[derive(Debug)]
pub(crate) struct MultiGoal {
    pub(crate) spec_slug: &'static str,
    pub(crate) bug_id: String,
}

pub(crate) fn fx_spec_multigoal(env: &FixtureEnv) -> MultiGoal {
    seed_project_row(env, FIX_PROJECT_KEY);
    create_multigoal_spec(env);

    let dual_json = format!(r#"["{MG_AC_DUAL}"]"#);
    let single_json = format!(r#"["{MG_AC_SINGLE}"]"#);
    let unsettled_json = format!(r#"["{MG_AC_UNSETTLED}"]"#);
    let added = batch_add_fixture(
        env,
        FIX_PROJECT_KEY,
        FIX_MULTIGOAL_SLUG,
        &[
            FixTask {
                ac_json: Some(&dual_json),
                ..FixTask::plain("mg-a", "多目标双命中甲")
            },
            FixTask {
                ac_json: Some(&dual_json),
                ..FixTask::plain("mg-b", "多目标双命中乙")
            },
            FixTask {
                ac_json: Some(&single_json),
                ..FixTask::plain("mg-c", "多目标单命中")
            },
            FixTask {
                ac_json: Some(&unsettled_json),
                ..FixTask::plain("mg-d", "多目标无结算")
            },
        ],
    );

    settle_multigoal_hit(env, "mg-a", MG_AC_DUAL, "fx-commit-dual-a");
    settle_multigoal_hit(env, "mg-b", MG_AC_DUAL, "fx-commit-dual-b");
    settle_multigoal_hit(env, "mg-c", MG_AC_SINGLE, "fx-commit-single");
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "mg-d"),
        TaskStatus::InProgress,
        "夹具多目标无结算任务开工",
    );

    append_first_pass_checkpoint(
        env,
        FIX_PROJECT_KEY,
        FIX_MULTIGOAL_SLUG,
        CheckpointSnapshots {
            tasks_total: 4,
            commits_total: 3,
            fixes_total: 0,
            evidence_debts_total: 0,
        },
    );
    walk_spec(
        env.specs(),
        &env.writer(),
        FIX_PROJECT_KEY,
        FIX_MULTIGOAL_SLUG,
        SpecStatus::AwaitingAcceptance,
    );

    MultiGoal {
        spec_slug: FIX_MULTIGOAL_SLUG,
        bug_id: record_multigoal_bug(env),
    }
}

fn create_settlement_files(env: &FixtureEnv) -> PathBuf {
    let png_path = env.project_root.join(ST_PNG_REL);
    std::fs::create_dir_all(png_path.parent().expect("证据目录父级")).expect("创建结算证据目录");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([17, 24, 39, 255]))
        .save(&png_path)
        .expect("写结算真 PNG 失败");
    let debt_spec_path = env.project_root.join(ST_DEBT_SPEC);
    std::fs::create_dir_all(debt_spec_path.parent().expect("欠账规格父级"))
        .expect("创建欠账规格目录");
    std::fs::write(&debt_spec_path, "# 夹具欠账旅程规格\n").expect("写欠账规格文件失败");
    png_path
}

fn create_settlement_spec(env: &FixtureEnv) {
    let slug = FIX_SETTLE_SLUG;
    env.specs()
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "夹具结算规格".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "结算夹具 Goal".to_owned(),
                    brief: None,
                    acs: vec![ST_AC_NINE.to_owned(), ST_AC_DEBT.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &env.writer(),
            fx_now(),
        )
        .expect("夹具结算 spec 建档失败");
}

fn add_settlement_tasks(env: &FixtureEnv) -> Vec<(String, String)> {
    let nine_ac_json = format!(r#"["{ST_AC_NINE}"]"#);
    let debt_ac_json = format!(r#"["{ST_AC_DEBT}"]"#);
    let nine_scope = r#"{"modified":["crates/forge-ui/tests/visual/fixtures.rs"]}"#;
    let nine_context = r#"{"CONVENTIONS":"docs/conventions/coding.md#test-deps"}"#;
    batch_add_fixture(
        env,
        FIX_PROJECT_KEY,
        FIX_SETTLE_SLUG,
        &[
            FixTask::plain("st-pre", "九段前置"),
            FixTask {
                brief: Some("九段夹具简报"),
                ac_json: Some(&nine_ac_json),
                scope_json: Some(nine_scope),
                context_json: Some(nine_context),
                depends_on: &["st-pre"],
                ..FixTask::plain("st-nine", "九段齐全任务")
            },
            FixTask {
                depends_on: &["st-nine"],
                ..FixTask::plain("st-post", "九段后继")
            },
            FixTask {
                ac_json: Some(&debt_ac_json),
                tiers_json: Some(r#"["ui"]"#),
                ..FixTask::plain("st-debt", "欠账任务")
            },
            FixTask::plain("st-double", "双结算任务"),
        ],
    )
}

/// 欠账任务结算：ui 档 + evidenceDebt 申报（`.spec.ts` 旅程规格在检出根上在场）。
fn settle_debt_task(env: &FixtureEnv, checkout_root: &str) {
    let debt_specs = [ST_DEBT_SPEC];
    let debt = EvidenceDebt {
        suite: "e2e",
        specs: &debt_specs,
        note: None,
    };
    let ac_results = format!(r#"[{{"criterion":"{ST_AC_DEBT}","met":true}}]"#);
    claim_fixture(
        env,
        FIX_PROJECT_KEY,
        FIX_SETTLE_SLUG,
        "st-debt",
        "fx-settle-debt-session",
    );
    submit_settlement(
        env,
        SettleArgs {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_SETTLE_SLUG,
            local_id: "st-debt",
            result: SubmitResult::Success,
            payload: "欠账夹具结算摘要",
            ac_results_json: Some(&ac_results),
            commit_hash: Some("fx-commit-debt"),
            session_id: Some("fx-settle-debt-session"),
            evidence: None,
            debt: Some(debt),
            checkout_root: Some(checkout_root),
        },
    );
}

/// 双结算任务：旧 success（seq 1）→ 人工回退 → 新 blocked（seq 2，同事务生成修复卡）。
fn settle_double_task(env: &FixtureEnv) {
    claim_fixture(
        env,
        FIX_PROJECT_KEY,
        FIX_SETTLE_SLUG,
        "st-double",
        "fx-settle-double-session",
    );
    submit_settlement(
        env,
        SettleArgs {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_SETTLE_SLUG,
            local_id: "st-double",
            result: SubmitResult::Success,
            payload: "双结算首轮成功",
            ac_results_json: Some(r#"[{"criterion":"夹具任务验收判据","met":true}]"#),
            commit_hash: Some("fx-commit-double-1"),
            session_id: Some("fx-settle-double-session"),
            evidence: None,
            debt: None,
            checkout_root: None,
        },
    );
}

/// 结算夹具：success（gates 全绿 + artifacts 真 PNG + 关联 AC met）与 blocked、
/// 同任务双结算（旧 success 新 blocked，读面取 seq 最大）、evidenceDebt 欠账、
/// 九段齐全任务与只含三段的任务。
#[derive(Debug)]
pub(crate) struct Settlements {
    pub(crate) spec_slug: &'static str,
    pub(crate) png_path: PathBuf,
}

pub(crate) fn fx_settlements(env: &FixtureEnv) -> Settlements {
    let png_path = create_settlement_files(env);
    create_settlement_spec(env);
    let added = add_settlement_tasks(env);
    let checkout_root = env.project_root.to_str().expect("检出根路径非法");

    // 九段齐全：前置完成 → claim（会话挂接）→ success + 运行证据 + 会话/修订记录。
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "st-pre"),
        TaskStatus::Completed,
        "夹具九段前置完成",
    );
    let artifacts = [ST_PNG_REL];
    let nine_evidence = RuntimeEvidence {
        face: "ui",
        artifacts: &artifacts,
        integration: &[],
        unit: &[],
        note: Some("夹具真机证据"),
    };
    let nine_ac_results = format!(r#"[{{"criterion":"{ST_AC_NINE}","met":true}}]"#);
    claim_fixture(
        env,
        FIX_PROJECT_KEY,
        FIX_SETTLE_SLUG,
        "st-nine",
        "fx-settle-nine-session",
    );
    submit_settlement(
        env,
        SettleArgs {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_SETTLE_SLUG,
            local_id: "st-nine",
            result: SubmitResult::Success,
            payload: "九段夹具结算摘要",
            ac_results_json: Some(&nine_ac_results),
            commit_hash: Some("fx-commit-nine"),
            session_id: Some("fx-settle-nine-session"),
            evidence: Some(nine_evidence),
            debt: None,
            checkout_root: Some(checkout_root),
        },
    );

    settle_debt_task(env, checkout_root);
    settle_double_task(env);

    // 双结算新 blocked：人工回退重开后 submit blocked（同事务生成修复卡）。
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "st-double"),
        TaskStatus::Interrupted,
        "夹具双结算回退复审",
    );
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "st-double"),
        TaskStatus::InProgress,
        "夹具双结算重开",
    );
    submit_settlement(
        env,
        SettleArgs {
            project_key: FIX_PROJECT_KEY,
            slug: FIX_SETTLE_SLUG,
            local_id: "st-double",
            result: SubmitResult::Blocked,
            payload: "双结算受阻：复审不通过",
            ac_results_json: None,
            commit_hash: None,
            session_id: Some("fx-settle-double-session"),
            evidence: None,
            debt: None,
            checkout_root: None,
        },
    );

    Settlements {
        spec_slug: FIX_SETTLE_SLUG,
        png_path,
    }
}

/// DAG 夹具：菱形 + 双入双出节点（d-d 双入 d-b/d-c、双出 d-e/d-f），
/// 前置状态覆盖 completed / blocked / 其它，容器任务 > 20 验「展开更多」，
/// 泳道四态各有卡。
#[derive(Debug)]
pub(crate) struct DagFixture {
    pub(crate) spec_slug: &'static str,
    pub(crate) task_total: usize,
}

pub(crate) const DAG_FILLER_COUNT: usize = 21;

fn create_dag_spec(env: &FixtureEnv) {
    env.specs()
        .create_spec(
            &CreateSpecInput {
                project_key: FIX_PROJECT_KEY.to_owned(),
                slug: FIX_DAG_SLUG.to_owned(),
                title: "夹具 DAG 规格".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "DAG 夹具 Goal".to_owned(),
                    brief: None,
                    acs: vec!["DAG 夹具 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &env.writer(),
            fx_now(),
        )
        .expect("夹具 DAG spec 建档失败");
}

fn add_dag_tasks(env: &FixtureEnv) -> Vec<(String, String)> {
    let fix_tasks = vec![
        FixTask::plain("d-a", "菱形源节点"),
        FixTask {
            depends_on: &["d-a"],
            ..FixTask::plain("d-b", "菱形左支")
        },
        FixTask {
            depends_on: &["d-a"],
            ..FixTask::plain("d-c", "菱形右支")
        },
        FixTask {
            depends_on: &["d-b", "d-c"],
            ..FixTask::plain("d-d", "双入双出节点")
        },
        FixTask {
            depends_on: &["d-d"],
            ..FixTask::plain("d-e", "菱形汇出左")
        },
        FixTask {
            depends_on: &["d-d"],
            ..FixTask::plain("d-f", "菱形汇出右")
        },
    ];
    let filler_ids: Vec<String> = (0..DAG_FILLER_COUNT)
        .map(|seq| format!("dg-{seq:02}"))
        .collect();
    let mut tasks = fix_tasks;
    for id in &filler_ids {
        tasks.push(FixTask::plain(id, "菱形填充卡"));
    }
    batch_add_fixture(env, FIX_PROJECT_KEY, FIX_DAG_SLUG, &tasks)
}

pub(crate) fn fx_dag(env: &FixtureEnv) -> DagFixture {
    create_dag_spec(env);
    let added = add_dag_tasks(env);

    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "d-a"),
        TaskStatus::Completed,
        "夹具菱形源完成",
    );
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "d-b"),
        TaskStatus::InProgress,
        "夹具菱形左支开工",
    );
    flow_fixture(
        env,
        FIX_PROJECT_KEY,
        &task_id_of(&added, "d-c"),
        TaskStatus::Blocked,
        "夹具菱形右支受阻",
    );

    DagFixture {
        spec_slug: FIX_DAG_SLUG,
        task_total: 6 + DAG_FILLER_COUNT,
    }
}

// ---- bug-paydown-3 1.3：非根工作区夹具（ui-usage §1.1 A / §1.3）----

/// 非根工作区夹具 spec slug（挂共享 '' 树键，两场景同用）。
pub(crate) const FIX_NONROOT_SPEC_SLUG: &str = "fx-nonroot-spec";
pub(crate) const FIX_NONROOT_SPEC_MARK: &str = "非根规格正文 NR-SPEC-BODY-MARK";
pub(crate) const FIX_NONROOT_DESIGN_MARK: &str = "非根设计正文 NR-DESIGN-BODY-MARK";
const FIX_NONROOT_AC: &str = "非根夹具验收判据";

/// 非根工作区夹具的落盘路径（工作区根逐段 join，三类文档各一）。
#[derive(Debug)]
pub(crate) struct NonrootWorkspace {
    pub(crate) workspace_root: PathBuf,
    pub(crate) spec_md_path: PathBuf,
    pub(crate) design_md_path: PathBuf,
    pub(crate) evidence_png_path: PathBuf,
}

/// 共享 '' 项目行 forge_dir 锚到指定目录（行缺席先预置）。
fn anchor_project_forge_dir(forge_root: &Path, forge_dir: &Path) {
    crate::project_seed::seed_project_row(forge_root, "p-shared-root", "", "共享走查项目");
    let conn = match forge_compose::open_forge_db(forge_root, &FixClock) {
        Ok(conn) => conn,
        Err(error) => panic!("锚定开库失败：{error}"),
    };
    let outcome = match conn.lock() {
        Ok(guard) => guard.execute(
            "UPDATE project_projects SET forge_dir = ?1 WHERE project_key = ''",
            [forge_dir.to_string_lossy().as_ref()],
        ),
        Err(error) => panic!("锚定连接锁中毒：{error}"),
    };
    if let Err(error) = outcome {
        panic!("锚定项目行 forge_dir 失败：{error}");
    }
}

/// 还原共享 '' 项目行 forge_dir 到默认锚（非根夹具场景结束时调用，
/// 避免污染同进程批内后续场景的文档根读面）。
pub(crate) fn restore_default_forge_dir(forge_root: &Path) {
    anchor_project_forge_dir(forge_root, &forge_root.join("project").join(".forge"));
}

/// 非根工作区夹具：工作区根落在 forge 根下的深层路径（逐段 join）；共享 ''
/// 项目行的 forge_dir 锚到 `<工作区根>/.forge`（任意工作区位置锚定），spec.md 经 FsDocWriter 生产写径，design.md 与证据
/// PNG 落盘，任务经生产写径结算带 evidence 产物——三类文档均可读出。
/// 幂等：spec 行已在即只重算路径返回（两场景共用）；消费方负责在场景结束
/// 时经 [`restore_default_forge_dir`] 还原项目行。
#[expect(
    clippy::too_many_lines,
    reason = "锚定项目行 / 建 spec / 设计与证据落盘 / 结算一条流水线，拆分会散落同一夹具语义"
)]
pub(crate) fn fx_nonroot_workspace(forge_root: &Path) -> NonrootWorkspace {
    let workspace_root = forge_root
        .join("nonroot")
        .join("workspace")
        .join("deep")
        .join("ws");
    std::fs::create_dir_all(&workspace_root).expect("创建非根工作区根");
    anchor_project_forge_dir(forge_root, &workspace_root.join(".forge"));
    let spec_dir = workspace_root
        .join(".forge")
        .join("specs")
        .join(FIX_NONROOT_SPEC_SLUG);
    let spec_md_path = spec_dir.join("spec.md");
    let design_md_path = spec_dir.join("design.md");
    let evidence_png_path = workspace_root.join("evidence").join("fx-nonroot.png");

    let conn = forge_compose::open_forge_db(forge_root, &FixClock).expect("非根夹具开库失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    if specs
        .find_spec("", FIX_NONROOT_SPEC_SLUG)
        .expect("查非根夹具 spec 失败")
        .is_some()
    {
        return NonrootWorkspace {
            workspace_root,
            spec_md_path,
            design_md_path,
            evidence_png_path,
        };
    }

    specs
        .create_spec(
            &CreateSpecInput {
                project_key: String::new(),
                slug: FIX_NONROOT_SPEC_SLUG.to_owned(),
                title: "非根工作区夹具规格".to_owned(),
                tiers: Some(vec!["ui".to_owned()]),
                goals: vec![GoalInput {
                    title: "非根夹具 Goal".to_owned(),
                    brief: None,
                    acs: vec![FIX_NONROOT_AC.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: Some(format!("# 非根夹具规格\n\n{FIX_NONROOT_SPEC_MARK}\n")),
                milestone_id: None,
            },
            &FsDocWriter {
                project_root: workspace_root.clone(),
            },
            fx_now(),
        )
        .expect("非根夹具建 spec 失败");
    std::fs::create_dir_all(&spec_dir).expect("创建非根 spec 目录");
    std::fs::write(
        &design_md_path,
        format!("# 非根夹具设计\n\n{FIX_NONROOT_DESIGN_MARK}\n"),
    )
    .expect("写非根 design.md");
    std::fs::create_dir_all(evidence_png_path.parent().expect("证据目录父级"))
        .expect("创建非根证据目录");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([17, 24, 39, 255]))
        .save(&evidence_png_path)
        .expect("写非根证据 PNG");

    let shared = specs.shared_conn();
    let mut guard = shared.lock().expect("非根夹具连接锁中毒");
    let ac_json = format!(r#"["{FIX_NONROOT_AC}"]"#);
    let tiers_json = r#"["ui"]"#;
    batch_add_tasks(
        &guard,
        &FixClock,
        &BatchAddTasksInput {
            project_key: "",
            slug: FIX_NONROOT_SPEC_SLUG,
            spec_tiers: None,
            tasks: &[BatchAddTaskItem {
                local_id: "fx-nr-a",
                title: "非根夹具证据任务",
                brief: None,
                acceptance_criteria_json: Some(ac_json.as_str()),
                priority: None,
                tiers_json: Some(tiers_json),
                scope_json: None,
                context_json: None,
                depends_on: &[],
                before: &[],
            }],
        },
    )
    .expect("非根夹具建卡失败");
    claim_task(
        &mut guard,
        &FixClock,
        &ClaimInput {
            project_key: "",
            slug: FIX_NONROOT_SPEC_SLUG,
            local_id: Some("fx-nr-a"),
            session_id: "fx-nr-session",
            predicate: None,
        },
    )
    .expect("非根夹具领取失败");
    let checkout_root = workspace_root.to_str().expect("非根工作区路径非法");
    let artifacts = ["evidence/fx-nonroot.png"];
    let ac_results = format!(r#"[{{"criterion":"{FIX_NONROOT_AC}","met":true}}]"#);
    submit(
        &mut guard,
        &FixClock,
        &SubmitInput {
            project_key: "",
            slug: FIX_NONROOT_SPEC_SLUG,
            local_id: "fx-nr-a",
            result: SubmitResult::Success,
            summary: Some("非根夹具证据结算"),
            blocked: None,
            ac_results_json: Some(ac_results.as_str()),
            commit_hash: Some("fx-commit-nonroot"),
            files: None,
            file_groups: None,
            gates: Some(SettlementGates {
                compile: Some(true),
                fmt: Some(true),
                lint: Some(true),
                test: Some(true),
                coverage: None,
            }),
            evidence: Some(RuntimeEvidence {
                face: "ui",
                artifacts: &artifacts,
                integration: &[],
                unit: &[],
                note: Some("非根夹具真机证据"),
            }),
            evidence_debt: None,
            checkout_root: Some(checkout_root),
            session_id: Some("fx-nr-session"),
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("非根夹具结算失败");

    NonrootWorkspace {
        workspace_root,
        spec_md_path,
        design_md_path,
        evidence_png_path,
    }
}
