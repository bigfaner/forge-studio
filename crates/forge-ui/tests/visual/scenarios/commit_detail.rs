//! 提交 pill 走查（studio-commit-detail Goal1，弹窗本体在后续卡）：
//! 证据行 pill 在场且文本为完整哈希前 8 位、悬停 tooltip 显示完整哈希、
//! 点击上抛「打开提交详情」请求到页面实体状态；bug 卡浮层「提交哈希」
//! 同一 pill 同一行为；无 commit_hash 结算不渲染 pill 且相邻证据元素在场。

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_project::service::{
    BugOutcome, BugService, RecordBugInput, ResolveBugInput, SessionContext,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput};
use forge_task::add::{BatchAddTaskItem, BatchAddTasksInput, batch_add_tasks};
use forge_task::claim::{ClaimInput, claim as claim_task};
use forge_task::submit::{BlockedInfo, SettlementGates, SubmitInput, SubmitResult, submit};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::pages::project::spec_detail::SpecDetailPage;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Bounds, ElementId, InputEvent as _, Modifiers, MouseMoveEvent, Pixels, SharedString, Size,
    Window, point, px,
};

use crate::harness::{Anchor, Scenario, Step, click as click_at, id, segment, settle_when};
use crate::scenarios::support::{click, expand_standalone_specs, fixture_act, page_text};

const SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

const PROJECT_KEY: &str = "";

const PILL_SLUG: &str = "sd-cd";
const PILL_AC: &str = "提交 pill 走查判据";
const PILL_TASK: &str = "cd-p-a";
const PILL_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

const BUG_SLUG: &str = "sd-cd-bug";
const BUG_AC: &str = "提交 pill Bug 卡走查判据";
const BUG_TASK: &str = "cd-b-a";
const BUG_COMMIT: &str = "fedcba9876543210fedcba9876543210fedcba98";

const NONE_SLUG: &str = "sd-cd-none";
const NONE_AC: &str = "无提交哈希走查判据";
const NONE_TASK: &str = "cd-n-a";

struct WallClock;
impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

/// 走查 runner 永不执行（bug 台账登记不经外部命令）。
struct FailRunner;
impl CommandRunner for FailRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "walkthrough runner never runs".to_owned(),
            timed_out: false,
        })
    }
}

fn eid(name: impl Into<SharedString>) -> ElementId {
    ElementId::from(name.into())
}

fn by(name: &'static str) -> Anchor {
    Anchor::By(eid(name))
}

fn page_of(studio: &Studio) -> gpui_kit::Entity<SpecDetailPage> {
    let view = studio
        .page_view(PageId::SpecDetail)
        .unwrap_or_else(|| panic!("规格详情页尚未创建"));
    view.downcast::<SpecDetailPage>()
        .unwrap_or_else(|_| panic!("规格详情页视图类型不符"))
}

/// 页面详情卡装配收敛。
fn settle_detail_loaded() -> Step {
    settle_when("详情卡装配收敛（KPI 与卡头标题在场）", |_, window, _| {
        window.try_find(eid("sd-kpi-total")).is_some()
            && window.try_find(eid("sd-card-title")).is_some()
    })
}

/// 到达规格详情并进入 AC 证据视图。
fn enter_evidence_view(slug: &'static str) -> Vec<Step> {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{slug}").into_boxed_str());
    let mut steps = expand_standalone_specs(spec_row);
    steps.extend(vec![
        click("独立 Spec 行（左树真实入口）", by(spec_row)),
        Step::Settle {
            describe: "切页到规格详情",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
        },
        settle_detail_loaded(),
        click("分段：AC 证据", segment("sd-view-seg", 1)),
        Step::Settle {
            describe: "证据视图收敛（Goal 块在场）",
            until: Box::new(|_, window, _| window.try_find(eid("sd-ev-goal-0")).is_some()),
        },
    ]);
    steps
}

fn open_bug_service() -> BugService {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, "p-sd-cd", PROJECT_KEY, "提交 pill 走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    BugService::from_parts(conn, Arc::new(FailRunner), Arc::new(WallClock))
}

/// 建独立 Spec + 一个任务（任务结算与否由调用方续写）。
fn build_spec_with_task(slug: &str, ac: &str, local_id: &str, title: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, &format!("p-{slug}"), PROJECT_KEY, "提交 pill 走查项目");
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "提交 pill 走查规格".to_owned(),
                tiers: Some(vec!["chore".to_owned()]),
                goals: vec![GoalInput {
                    title: "G1".to_owned(),
                    brief: None,
                    acs: vec![ac.to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建提交 pill 走查 spec");
    let ac_json: &'static str = Box::leak(format!(r#"["{ac}"]"#).into_boxed_str());
    let guard = conn.lock().expect("连接锁");
    let items = vec![BatchAddTaskItem {
        local_id,
        title,
        brief: None,
        acceptance_criteria_json: Some(ac_json),
        priority: None,
        tiers_json: Some(r#"["chore"]"#),
        scope_json: None,
        context_json: None,
        depends_on: &[],
        before: &[],
    }];
    batch_add_tasks(
        &guard,
        &WallClock,
        &BatchAddTasksInput {
            project_key: PROJECT_KEY,
            slug,
            spec_tiers: None,
            tasks: &items,
        },
    )
    .expect("建提交 pill 走查任务");
}

/// 任务领取 → 提交 success（gates 全绿 + 指定提交哈希）。
fn settle_task_with_commit(slug: &str, local_id: &str, commit: Option<&str>) {
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let mut guard = conn.lock().expect("连接锁");
    let session = "cd-pill-session";
    claim_task(
        &mut guard,
        &WallClock,
        &ClaimInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: Some(local_id),
            session_id: session,
            predicate: None,
        },
    )
    .unwrap_or_else(|error| panic!("领取提交 pill 走查任务失败：{error}"));
    let ac = if slug == PILL_SLUG {
        PILL_AC
    } else {
        BUG_AC
    };
    let ac_results_json = format!(r#"[{{"criterion":"{ac}","met":true}}]"#);
    submit(
        &mut guard,
        &WallClock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug,
            local_id,
            result: SubmitResult::Success,
            summary: Some("提交 pill 走查结算"),
            blocked: None,
            ac_results_json: Some(&ac_results_json),
            commit_hash: commit,
            files: None,
            file_groups: None,
            gates: Some(SettlementGates {
                compile: Some(true),
                fmt: Some(true),
                lint: Some(true),
                test: Some(true),
                coverage: None,
            }),
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: Some(session),
            key_decisions: &[],
            notes: None,
        },
    )
    .unwrap_or_else(|error| panic!("结算提交 pill 走查任务失败：{error}"));
}

/// 场景 1 夹具：带提交哈希结算的证据行。
fn build_pill_fixture() {
    build_spec_with_task(PILL_SLUG, PILL_AC, PILL_TASK, "提交 pill 走查任务");
    settle_task_with_commit(PILL_SLUG, PILL_TASK, Some(PILL_COMMIT));
}

/// 场景 2 夹具：Fixed 结算（带提交哈希）的 bug 卡。
fn build_bug_pill_fixture() {
    build_spec_with_task(BUG_SLUG, BUG_AC, BUG_TASK, "提交 pill Bug 卡走查任务");
    settle_task_with_commit(BUG_SLUG, BUG_TASK, Some(BUG_COMMIT));
    let bugs = open_bug_service();
    let bug_id = bugs
        .record_bug(
            &RecordBugInput {
                project_key: PROJECT_KEY.to_owned(),
                summary: "提交 pill 走查缺陷".to_owned(),
                bug_desc: "走查夹具缺陷".to_owned(),
                trigger_desc: "打开规格详情".to_owned(),
                expected: "pill 可点".to_owned(),
                actual: "夹具记录".to_owned(),
                suspected: None,
                error_type: Some("ui-defect".to_owned()),
                recurrence_of: None,
                source_task_id: Some(BUG_TASK.to_owned()),
                container_slug: Some(BUG_SLUG.to_owned()),
            },
            &SessionContext::default(),
        )
        .expect("记提交 pill 走查 Bug")
        .card
        .row
        .id;
    bugs
        .resolve_bug(
            &ResolveBugInput {
                project_key: PROJECT_KEY.to_owned(),
                bug_id,
                outcome: BugOutcome::Fixed,
                commit_hash: Some(BUG_COMMIT.to_owned()),
                fix_approach: Some("走查夹具修复方案".to_owned()),
                unresolved_reason: None,
                close_kind: None,
                close_reason: None,
                duplicate_of: None,
            },
            &SessionContext::default(),
        )
        .expect("结算提交 pill 走查 Bug");
}

/// 场景 3 夹具：任务 blocked 结算（有结算、无 commit_hash）→ 证据行无 pill。
fn build_no_hash_fixture() {
    build_spec_with_task(NONE_SLUG, NONE_AC, NONE_TASK, "无提交哈希走查任务");
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let mut guard = conn.lock().expect("连接锁");
    let session = "cd-none-session";
    claim_task(
        &mut guard,
        &WallClock,
        &ClaimInput {
            project_key: PROJECT_KEY,
            slug: NONE_SLUG,
            local_id: Some(NONE_TASK),
            session_id: session,
            predicate: None,
        },
    )
    .expect("领取无提交哈希走查任务");
    let ac_results_json = format!(r#"[{{"criterion":"{NONE_AC}","met":false}}]"#);
    submit(
        &mut guard,
        &WallClock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: NONE_SLUG,
            local_id: NONE_TASK,
            result: SubmitResult::Blocked,
            summary: None,
            blocked: Some(BlockedInfo {
                reason: "无提交哈希走查受阻",
                kind: None,
                recurrence_of: None,
            }),
            ac_results_json: Some(&ac_results_json),
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: None,
            session_id: Some(session),
            key_decisions: &[],
            notes: None,
        },
    )
    .expect("结算无提交哈希走查任务");
}

/// 快照注册表里按元素名尾段找可见元素的 bounds（动态 id 的可靠观测面）。
fn visible_snapshot_bounds(
    window: &Window,
    name_contains: &str,
) -> Option<Bounds<Pixels>> {
    gpui_kit::base::test_support::snapshots(window)
        .into_iter()
        .filter(gpui_kit::test::ElementSnapshot::visible)
        .filter(|entry| {
            entry.path().last().is_some_and(|id| {
                format!("{id:?}").contains(name_contains)
            })
        })
        .map(|entry| entry.bounds())
        .next()
}

/// 悬停目标元素中心（真实 MouseMove，驱动 tooltip 延迟显示）。
fn hover_center(element: &'static str) -> Step {    Step::Act {
        describe: "悬停提交 pill（tooltip 触发）",
        action: Box::new(move |_, window, cx| {
            let center = window.find(eid(element)).bounds().center();
            window.dispatch_event(
                MouseMoveEvent {
                    position: center,
                    modifiers: Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        }),
    }
}

/// 场景 1：证据行提交 pill 在场、文本前 8 位、tooltip 完整哈希、点击上抛请求。
fn evidence_pill_scenario() -> Scenario {
    Scenario {
        name: "commit-pill-evidence",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造提交 pill 证据行夹具", &[], || {
                build_pill_fixture();
            })];
            steps.extend(enter_evidence_view(PILL_SLUG));
            steps.extend(vec![
                Step::ExpectState(Box::new(|_, window, _| {
                    let pill = window
                        .try_find(eid("sd-ev-commit-0-0-0"))
                        .unwrap_or_else(|| panic!("证据行提交 pill 应在场"));
                    assert!(pill.visible(), "证据行提交 pill 应可见");
                    let text = page_text(window);
                    assert!(
                        text.contains(&PILL_COMMIT[..8]),
                        "pill 文本应为完整哈希前 8 位"
                    );
                    assert!(
                        !text.contains(&PILL_COMMIT[..12]),
                        "未悬停时不应显示完整哈希（前 12 位亦不可见）"
                    );
                    assert!(
                        window.try_find(eid("tooltip-popup")).is_none(),
                        "未悬停时不应有 tooltip 弹层"
                    );
                    assert_eq!(
                        pill.label().map(|label| label.replace(' ', "")),
                        Some(PILL_COMMIT.to_owned()),
                        "pill 可读名（tooltip 文本）应为完整哈希"
                    );
                })),
                hover_center("sd-ev-commit-0-0-0"),
                // tooltip 走查口径同 ledger-table-tooltip：悬停帧截图取证（弹层元素
                // 不在走查可查询注册表内），完整哈希内容由 pill 可读名断言钉住。
                Step::Snapshot("commit-pill-tooltip"),
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "打开提交详情请求已上抛到页面实体状态",
                    until: Box::new(|studio, _, cx| {
                        page_of(studio).read(cx).commit_open_request() == Some(PILL_COMMIT)
                    }),
                },
                Step::Snapshot("commit-pill-evidence"),
            ]);
            steps
        },
    }
}

/// 场景 2：bug 卡浮层「提交哈希」pill 同一形态同一行为。
fn bug_card_pill_scenario() -> Scenario {
    let spec_row: &'static str = Box::leak(format!("tree-spec-{BUG_SLUG}").into_boxed_str());
    // Bug 行 id 由 record_bug 生成（UUID），只能在 Act 内解析后经泄漏槽传给后续步骤。
    let row: &'static RefCell<&'static str> =
        Box::leak(Box::new(RefCell::new("sd-bug-row-")));
    let mut steps = vec![Step::Act {
        describe: "生产写径构造 Bug 卡提交 pill 夹具",
        action: Box::new(move |_, _, _| {
            crate::scenarios::support::archive_shared_spec_tree(&catalog::forge_home(), &[]);
            build_bug_pill_fixture();
            *row.borrow_mut() = Box::leak(latest_bug_row_id().into_boxed_str());
        }),
    }];
    steps.extend(expand_standalone_specs(spec_row));
    steps.extend(vec![
        click("独立 Spec 行（左树真实入口）", by(spec_row)),
        Step::Settle {
            describe: "切页到规格详情",
            until: Box::new(|studio, _, _| studio.current_page() == PageId::SpecDetail),
        },
        settle_detail_loaded(),
        // Bug 卡在四视图卡之下：滚动中画布入视口（折叠线以下收不到绘制）。
        Step::Scroll {
            control: "规格详情中画布",
            at: Anchor::By(eid("sd-canvas")),
            delta: point(px(0.), px(900.)),
        },
        Step::Settle {
            describe: "Bug 卡行可见（快照注册表口径）",
            until: Box::new(move |_, window, _| {
                visible_snapshot_bounds(window, &format!("sd-bug-row-{}", *row.borrow()))
                    .is_some()
            }),
        },
        Step::Act {
            describe: "点击 Bug 行开详情弹窗（快照 bounds 定心真实点击）",
            action: Box::new(move |_, window, cx| {
                let name = format!("sd-bug-row-{}", *row.borrow());
                let center = visible_snapshot_bounds(window, &name)
                    .unwrap_or_else(|| panic!("Bug 行 {name} 应可见"))
                    .center();
                click_at(window, &Anchor::At(center), cx);
            }),
        },
        Step::Settle {
            describe: "Bug 详情弹窗入场（detail-title 在场 + 装载目标收敛）",
            until: Box::new(|studio, window, cx| {
                window.try_find(eid("detail-title")).is_some()
                    && page_of(studio).read(cx).bug_detail_id().is_some()
            }),
        },
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(
                visible_snapshot_bounds(window, "bug-commit-pill").is_some(),
                "bug 卡「提交哈希」pill 应可见"
            );
            assert!(
                page_text(window).contains(&BUG_COMMIT[..8]),
                "bug 卡 pill 文本应为完整哈希前 8 位"
            );
        })),
        Step::Act {
            describe: "点击 bug 卡提交 pill（快照 bounds 定心真实点击）",
            action: Box::new(|_, window, cx| {
                let center = visible_snapshot_bounds(window, "bug-commit-pill")
                    .unwrap_or_else(|| panic!("bug 卡「提交哈希」pill 应可见"))
                    .center();
                click_at(window, &Anchor::At(center), cx);
            }),
        },
        Step::Settle {
            describe: "打开提交详情请求已上抛到页面实体状态",
            until: Box::new(|studio, _, cx| {
                page_of(studio).read(cx).commit_open_request() == Some(BUG_COMMIT)
            }),
        },
        Step::Snapshot("commit-pill-bug-dialog"),
    ]);
    Scenario {
        name: "commit-pill-bug-dialog",
        size: SIZE,
        ignored: false,
        steps,
    }
}

/// 夹具建完 bug 后按 container 反查行 id（record_bug 生成 UUID，无法提前静态化）。
fn latest_bug_row_id() -> String {
    // build_bug_pill_fixture 已在上一 Act 执行；这里按 container 反查最新 bug id。
    let home = catalog::forge_home();
    let conn = forge_compose::open_forge_db(&home, &WallClock).expect("临时库打开失败");
    let guard = conn.lock().expect("连接锁");
    guard
        .prepare(
            "SELECT id FROM project_bugs WHERE project_key = ?1 AND container_slug = ?2 \
             ORDER BY created_at DESC LIMIT 1",
        )
        .and_then(|mut statement| {
            statement.query_row([PROJECT_KEY, BUG_SLUG], |row| row.get::<_, String>(0))
        })
        .expect("查走查 Bug 行 id")
}

/// 场景 3：无 commit_hash 结算不渲染 pill，相邻「任务」label 在场（防假绿锚）。
fn no_hash_scenario() -> Scenario {
    Scenario {
        name: "commit-pill-no-hash",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造无提交哈希夹具", &[], || {
                build_no_hash_fixture();
            })];
            steps.extend(enter_evidence_view(NONE_SLUG));
            steps.extend(vec![
                Step::ExpectState(Box::new(|_, window, _| {
                    assert!(
                        window.try_find(eid("sd-ev-commit-0-0-0")).is_none(),
                        "无 commit_hash 结算不得渲染提交 pill"
                    );
                    let label = window
                        .try_find(eid("sd-ev-lbl-task-0-0-0"))
                        .unwrap_or_else(|| panic!("相邻「任务」label 应在场（防假绿锚）"));
                    assert!(label.visible(), "相邻「任务」label 应可见");
                })),
                Step::Snapshot("commit-pill-no-hash"),
            ]);
            steps
        },
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        evidence_pill_scenario(),
        bug_card_pill_scenario(),
        no_hash_scenario(),
    ]
}
