//! 提交 pill 走查（studio-commit-detail Goal1，弹窗本体在后续卡）：
//! 证据行 pill 在场且文本为完整哈希前 8 位、悬停 tooltip 显示完整哈希、
//! 点击上抛「打开提交详情」请求到页面实体状态；bug 卡浮层「提交哈希」
//! 同一 pill 同一行为；无 commit_hash 结算不渲染 pill 且相邻证据元素在场。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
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
    App, Bounds, ElementId, Entity, InputEvent as _, Modifiers, MouseMoveEvent, Pixels,
    SharedString, Size, Window, point, px,
};

use crate::harness::{Anchor, Scenario, Step, click as click_at, id, segment, settle_when};
use crate::scenarios::support::{click, expand_standalone_specs, fixture_act, page_text};
use crate::scenarios::support::seed_commit_dialog_project;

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
const BUG_BRANCH: &str = "walk-pill";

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

fn page_of(studio: &Studio) -> Entity<SpecDetailPage> {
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
    let ac = match slug {
        PILL_SLUG => PILL_AC,
        NONE_SLUG => NONE_AC,
        BUG_SLUG => BUG_AC,
        _ => DIALOG_AC,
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
                branch: Some(BUG_BRANCH.to_owned()),
                commit_hash: Some(BUG_COMMIT.to_owned()),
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
            assert!(
                visible_snapshot_bounds(window, &format!("tag-⑂ {BUG_BRANCH}")).is_some(),
                "登记现场分支应以带 ⑂ 的 chip 展示：{BUG_BRANCH}"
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

// ===== 提交详情弹窗走查（Goal3）：四态 + 状态机 =====

const DIALOG_AC: &str = "提交详情弹窗走查判据";

/// 走查 git 可用性探针；缺席时输出可识别 SKIP-MARKER（记入 index.md 取证）。
fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn require_git() -> bool {
    if git_available() {
        return true;
    }
    println!("SKIP-MARKER: git-not-found — commit-detail dialog scenario skipped, not exercised");
    false
}

/// 走查临时仓留到进程结束（Box::leak 不 Drop），由系统临时目录清理兜底。
fn run_git_in(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap_or_else(|error| panic!("git {args:?} 运行失败：{error}"));
    assert!(status.success(), "git {args:?} 非零退出：{status}");
}

/// 建临时仓并做一次提交，返回（仓库根，40 位提交哈希）。
fn temp_commit_repo(files: &[(&str, &str)], message: &str, allow_empty: bool) -> (PathBuf, String) {
    let dir: &'static tempfile::TempDir =
        Box::leak(Box::new(tempfile::tempdir().expect("临时仓目录")));
    let root = dir.path().to_path_buf();
    run_git_in(&root, &["init", "-b", "main"]);
    run_git_in(&root, &["config", "user.email", "walkthrough@example.com"]);
    run_git_in(&root, &["config", "user.name", "走查提交者"]);
    for (name, content) in files {
        std::fs::write(root.join(name), content).expect("写走查文件");
    }
    run_git_in(&root, &["add", "."]);
    if allow_empty {
        run_git_in(&root, &["commit", "--allow-empty", "-m", message]);
    } else {
        run_git_in(&root, &["commit", "-m", message]);
    }
    let hash = rev_parse_head(&root);
    (root, hash)
}

/// 两提交仓：首提交三行，次提交改中间一行（新侧：上下文 / 新增 / 上下文）。
fn temp_repo_modified_file() -> (PathBuf, String) {
    let (root, _) = temp_commit_repo(
        &[("sample.txt", "第一行\n第二行\n第三行\n")],
        "首提交",
        false,
    );
    std::fs::write(root.join("sample.txt"), "第一行\n第二行改\n第三行\n").expect("改写走查文件");
    run_git_in(&root, &["add", "."]);
    run_git_in(&root, &["commit", "-m", "修改中间行"]);
    let hash = rev_parse_head(&root);
    (root, hash)
}
fn rev_parse_head(root: &Path) -> String {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .expect("rev-parse HEAD");
    assert!(output.status.success(), "rev-parse HEAD 非零退出");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// 两提交仓 + 删除第一提交的松散对象：目标哈希与仓库探测均健康，
/// 但 rev-list 回溯父提交失败 → 读面 typed 非零退出错误（读取失败文案）。
fn temp_repo_with_missing_parent_object() -> (PathBuf, String) {
    let (root, _) = temp_commit_repo(&[("base.txt", "第一笔\n")], "第一笔提交", false);
    run_git_in(&root, &["commit", "--allow-empty", "-m", "第二笔提交"]);
    let hash = rev_parse_head(&root);
    let parent = {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "HEAD~1"])
            .current_dir(&root)
            .output()
            .expect("rev-parse HEAD~1");
        assert!(output.status.success(), "rev-parse HEAD~1 非零退出");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let object = root
        .join(".git")
        .join("objects")
        .join(&parent[..2])
        .join(&parent[2..]);
    std::fs::remove_file(&object).expect("删除父提交松散对象");
    (root, hash)
}

/// 本仓库检出根（walkthrough 进程 cwd = crates/forge-ui，上跳两级）。
fn checkout_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .expect("检出根解析")
}

/// 弹窗场景夹具：建独立 spec/任务 + 结算带真实哈希 + 项目行指向场景临时仓。
fn build_dialog_fixture(
    slug: &'static str,
    task: &'static str,
    commit: &str,
    forge_dir: &Path,
    worktree_dir: &Path,
) {
    build_spec_with_task(slug, DIALOG_AC, task, "提交详情弹窗走查任务");
    seed_commit_dialog_project(&catalog::forge_home(), forge_dir, worktree_dir);
    settle_task_with_commit(slug, task, Some(commit));
}

/// 泄漏槽：跨步骤记录骨架屏是否被观测到（Settle 轮询期间采样）。
fn skeleton_seen_slot() -> &'static RefCell<bool> {
    Box::leak(Box::new(RefCell::new(false)))
}

/// 场景 1（弹窗部分）：点击 pill 弹出弹窗，标题区四项（完整哈希 / 标题 / 作者 / 时间）。
fn dialog_header_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-header",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_commit_repo(
        &[("a.txt", "第一行\n第二行\n")],
        "提交详情走查提交",
        false,
    );
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-dlg";
    Scenario {
        name: "commit-dialog-header",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造弹窗标题区夹具", &[], || {
                build_dialog_fixture(slug, "cd-d-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "弹窗开且读面收敛到 Loaded（骨架消失）",
                    until: Box::new(|studio, window, cx| {
                        let dialog = window.try_find(eid("cd-dialog")).is_some();
                        let skeleton = window.try_find(eid("cd-skeleton")).is_some();
                        let loaded = page_of(studio)
                            .read(cx)
                            .commit_dialog_entity()
                            .is_some_and(|state| state.read(cx).phase().tag() == "loaded");
                        dialog && !skeleton && loaded
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    let title = window
                        .try_find(eid("cd-title"))
                        .unwrap_or_else(|| panic!("cd-title 应在场"));
                    assert!(
                        title
                            .label()
                            .is_some_and(|label| label.contains("提交详情走查提交")),
                        "cd-title 应显示提交标题（accessibility label）"
                    );
                    let hash_anchor = window
                        .try_find(eid("cd-hash"))
                        .unwrap_or_else(|| panic!("cd-hash 应在场"));
                    assert_eq!(
                        hash_anchor.label(),
                        Some(commit),
                        "cd-hash 应显示完整哈希"
                    );
                    assert!(
                        window.try_find(eid("cd-author")).is_some(),
                        "cd-author 应在场"
                    );
                    assert!(
                        window.try_find(eid("cd-time")).is_some(),
                        "cd-time 应在场"
                    );
                    assert!(
                        window.try_find(eid("cd-hash-copy")).is_some(),
                        "复制按钮应在场"
                    );
                })),
                Step::Snapshot("commit-dialog-header"),
                Step::Keystrokes { text: "escape" },
                Step::Settle {
                    describe: "Esc 关闭弹窗（cd-dialog 无命中）",
                    until: Box::new(|_, window, _| window.try_find(eid("cd-dialog")).is_none()),
                },
            ]);
            steps
        },
    }
}

/// 场景 6：空提交 → 空态文案。
fn dialog_empty_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-empty",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_commit_repo(&[], "空态走查提交", true);
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-empty";
    Scenario {
        name: "commit-dialog-empty",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造空态夹具", &[], || {
                build_dialog_fixture(slug, "cd-e-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "空态收敛（cd-empty 在场）",
                    until: Box::new(|_, window, _| {
                        window.try_find(eid("cd-empty")).is_some()
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    let anchor = window
                        .try_find(eid("cd-empty"))
                        .unwrap_or_else(|| panic!("cd-empty 应在场"));
                    assert_eq!(
                        anchor.label(),
                        Some("该提交没有变更文件"),
                        "空态文案应在场（accessibility label）"
                    );
                    assert!(
                        window.try_find(eid("cd-retry")).is_none()
                            && window.try_find(eid("cd-not-found")).is_none(),
                        "空态不得与失败态并存"
                    );
                })),
                Step::Snapshot("commit-dialog-empty"),
            ]);
            steps
        },
    }
}

/// 场景 10：工作区外真实哈希 → 找不到文案（短哈希 = 前 8 位）。
fn dialog_not_found_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-not-found",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    // 临时仓在系统临时目录（工作区外），其哈希在检出根不可达。
    let (repo, commit) = temp_commit_repo(&[("x.txt", "工作区外\n")], "工作区外走查提交", false);
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let root = checkout_root();
    let forge_dir: &'static Path = Box::leak(root.join(".forge").into_boxed_path());
    let empty: &'static Path = Box::leak(PathBuf::new().into_boxed_path());
    let _keep_repo: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-nf";
    Scenario {
        name: "commit-dialog-not-found",
        size: SIZE,
        ignored: false,
        steps: {
            let short = Box::leak(commit[..8].to_owned().into_boxed_str());
            let mut steps = vec![fixture_act("生产写径构造找不到夹具", &[], || {
                build_dialog_fixture(slug, "cd-nf-a", commit, forge_dir, empty);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "找不到终态收敛（cd-not-found 在场）",
                    until: Box::new(|_, window, _| {
                        window.try_find(eid("cd-not-found")).is_some()
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    let expected = format!("当前工作区找不到该提交 {short}");
                    let anchor = window
                        .try_find(eid("cd-not-found"))
                        .unwrap_or_else(|| panic!("cd-not-found 应在场"));
                    assert_eq!(
                        anchor.label(),
                        Some(expected.as_str()),
                        "找不到文案应含前 8 位短哈希"
                    );
                    assert!(
                        window.try_find(eid("cd-empty")).is_none()
                            && window.try_find(eid("cd-retry")).is_none(),
                        "找不到态不得与空态/失败态并存"
                    );
                })),
                Step::Snapshot("commit-dialog-not-found"),
            ]);
            steps
        },
    }
}

/// 场景 11：父提交对象缺失 → 读取失败文案，重试可再发同一哈希。
fn dialog_read_failed_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-read-failed",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_with_missing_parent_object();
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-fail";
    Scenario {
        name: "commit-dialog-read-failed",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造读取失败夹具", &[], move || {
                build_dialog_fixture(slug, "cd-f-a", &commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "读取失败终态收敛（cd-retry 在场）",
                    until: Box::new(|_, window, _| {
                        window.try_find(eid("cd-retry")).is_some()
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    let anchor = window
                        .try_find(eid("cd-retry"))
                        .unwrap_or_else(|| panic!("cd-retry 应在场"));
                    assert_eq!(
                        anchor.label(),
                        Some("读取失败，请重试"),
                        "读取失败文案应在场"
                    );
                    assert!(
                        window.try_find(eid("cd-empty")).is_none()
                            && window.try_find(eid("cd-not-found")).is_none(),
                        "失败文案与空态/找不到互相可区分"
                    );
                })),
                click("请重试按钮", id("cd-retry-btn")),
                Step::Settle {
                    describe: "重试后仍落读取失败（重发同一哈希）",
                    until: Box::new(|_, window, _| window.try_find(eid("cd-retry")).is_some()),
                },
                Step::Snapshot("commit-dialog-read-failed"),
            ]);
            steps
        },
    }
}

/// 场景 12：骨架屏观测 + 同哈希在途复用 + 切哈希旧结果不回填（§8 状态机）。
#[expect(
    clippy::too_many_lines,
    reason = "骨架/复用/切哈希三段共用同一夹具与断言锚，单函数保持状态机叙事连贯"
)]
fn dialog_loading_dedupe_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-loading-dedupe",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_commit_repo(
        &[("f.txt", "在途复用走查\n")],
        "在途复用走查提交",
        false,
    );
    let (_, outside_commit) =
        temp_commit_repo(&[("g.txt", "切哈希走查\n")], "切哈希走查提交", false);
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-load";
    let seen = skeleton_seen_slot();
    let outside_short: &'static str = Box::leak(outside_commit[..8].to_owned().into_boxed_str());
    let outside: &'static str = Box::leak(outside_commit.into_boxed_str());
    Scenario {
        name: "commit-dialog-loading-dedupe",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造在途复用夹具", &[], || {
                build_dialog_fixture(slug, "cd-l-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "骨架屏采样并收敛到 Loaded（真实读面返回）",
                    until: Box::new(move |studio, window, cx| {
                        if window.try_find(eid("cd-skeleton")).is_some() {
                            *seen.borrow_mut() = true;
                        }
                        window.try_find(eid("cd-skeleton")).is_none()
                            && window.try_find(eid("cd-title")).is_some()
                            && page_of(studio)
                                .read(cx)
                                .commit_dialog_entity()
                                .is_some_and(|state| state.read(cx).phase().tag() == "loaded")
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    assert!(*seen.borrow(), "等待期应观测到 cd-skeleton 骨架屏");
                    let hash_anchor = window
                        .try_find(eid("cd-hash"))
                        .unwrap_or_else(|| panic!("cd-hash 应在场"));
                    assert_eq!(
                        hash_anchor.label(),
                        Some(commit),
                        "Loaded 态应显示完整哈希"
                    );
                })),
                Step::Keystrokes { text: "escape" },
                Step::Settle {
                    describe: "弹窗关闭",
                    until: Box::new(|_, window, _| window.try_find(eid("cd-dialog")).is_none()),
                },
                // 同哈希重开：复用已装载实体，不发新请求（generation / 读数不变）。
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                Step::Settle {
                    describe: "同哈希重开弹窗（复用已装载结果）",
                    until: Box::new(|_, window, _| {
                        window.try_find(eid("cd-dialog")).is_some()
                            && window.try_find(eid("cd-skeleton")).is_none()
                    }),
                },
                Step::ExpectState(Box::new(move |studio, _, cx| {
                    let state = page_of(studio)
                        .read(cx)
                        .commit_dialog_entity()
                        .unwrap_or_else(|| panic!("弹窗实体应在场"));
                    let snapshot = state.read(cx);
                    assert_eq!(
                        (snapshot.generation(), snapshot.read_requests()),
                        (0, 1),
                        "同哈希重开应复用实体：generation=0、后台读恰 1 次"
                    );
                })),
                // 状态机在途复用：Loading 中同哈希二次 request 被忽略。
                Step::Act {
                    describe: "Loading 中同哈希连发两次 request（第二次应被忽略）",
                    action: Box::new(move |studio, _, cx| {
                        let state = page_of(studio.read(cx))
                            .read(cx)
                            .commit_dialog_entity()
                            .expect("弹窗实体应在场");
                        state.update(cx, |state, cx| state.request(commit, cx));
                        let (generation, requests) = {
                            let snapshot = state.read(cx);
                            (snapshot.generation(), snapshot.read_requests())
                        };
                        state.update(cx, |state, cx| state.request(commit, cx));
                        let snapshot = state.read(cx);
                        assert_eq!(
                            (snapshot.generation(), snapshot.read_requests()),
                            (generation, requests),
                            "同哈希且 Loading 中 request 必须被忽略（在途复用）"
                        );
                        assert_eq!(generation, 1, "首次切请求应 generation+1");
                    }),
                },
                // 切哈希：generation+1，旧哈希结果不回填。
                Step::Act {
                    describe: "切到工作区外哈希（generation+1）",
                    action: Box::new(move |studio, _, cx| {
                        let state = page_of(studio.read(cx))
                            .read(cx)
                            .commit_dialog_entity()
                            .expect("弹窗实体应在场");
                        state.update(cx, |state, cx| state.request(outside, cx));
                    }),
                },
                Step::Settle {
                    describe: "切哈希后落找不到终态（旧结果已丢弃）",
                    until: Box::new(move |_, window, _| {
                        window
                            .try_find(eid("cd-not-found"))
                            .is_some_and(|anchor| anchor.visible())
                    }),
                },
                Step::ExpectState(Box::new(move |_, window, _| {
                    let title = window
                        .try_find(eid("cd-title"))
                        .unwrap_or_else(|| panic!("cd-title 应在场"));
                    assert_eq!(
                        title.label(),
                        Some(outside_short),
                        "切哈希后标题应回落为新哈希短哈希"
                    );
                    assert!(
                        !title
                            .label()
                            .is_some_and(|label| label.contains("在途复用走查提交")),
                        "旧哈希结果不得回填（标题不残留）"
                    );
                })),
                Step::Snapshot("commit-dialog-loading-dedupe"),
            ]);
            steps
        },
    }
}

// ===== 提交详情弹窗：Diff Split 视图走查（Goal3 AC2/AC3/AC5/AC6/AC7）=====
// 断言锚只取 gpui-kit Diff 组件的注册可查表面：collapse-file 按钮（label 携带
// 文件路径与展开态）、增删统计（test_text）、source 行（value 携带行文本）、
// ("line", ix) 行号；文件头路径/状态字的绘制文本未注册，形态以截图取证。

/// Diff 行级元素 id（组件原生 ("line", 行号) 命名空间）。
fn cell_id(name: &'static str, ix: usize) -> ElementId {
    ElementId::NamedInteger(name.into(), ix as u64)
}

/// 全窗 source 行文本（value 携带行文本；空 = 收起/无 diff 行）。
fn source_rows(window: &Window) -> Vec<String> {
    gpui_kit::base::test_support::try_find_all(window, &[], &ElementId::from("source"))
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| entry.value().map(str::to_owned))
        .collect()
}

/// 按 y 排序的 collapse-file 按钮 label（含「Collapse/Expand + 文件路径」）。
fn collapse_button_paths(window: &Window) -> Vec<String> {
    let mut buttons = gpui_kit::base::test_support::try_find_all(
        window,
        &[],
        &ElementId::from("collapse-file"),
    )
    .unwrap_or_default();
    buttons.sort_by_key(|entry| (entry.bounds().origin.y, entry.bounds().origin.x));
    buttons
        .iter()
        .filter_map(|entry| entry.label().map(str::to_owned))
        .collect()
}

/// 第 ix 个文件头行内的绘制文本（组件注册面：增删统计）。
fn row_text(window: &Window, ix: usize) -> String {
    let row = ElementId::NamedInteger("diff-file".into(), ix as u64);
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .filter(|entry| entry.path().contains(&row))
        .map(|entry| entry.text().to_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 弹窗 Loaded 且 cd-diff 在场（骨架消失、四态收敛）。
fn settle_commit_loaded() -> Step {
    settle_when(
        "弹窗收敛到 Loaded（cd-dialog 在场、骨架消失）",
        |studio, window, cx| {
            window.try_find(eid("cd-dialog")).is_some()
                && window.try_find(eid("cd-skeleton")).is_none()
                && page_of(studio)
                    .read(cx)
                    .commit_dialog_entity()
                    .is_some_and(|state| state.read(cx).phase().tag() == "loaded")
        },
    )
}

/// 场景 4 夹具仓：一次提交同时含新增/修改/删除/重命名 + 大小写字节序样本。
fn temp_repo_multi_state() -> (PathBuf, String) {
    let (root, _) = temp_commit_repo(
        &[
            ("keep.txt", "原始内容\n"),
            ("old.txt", "旧名文件\n"),
            ("del.txt", "待删除\n"),
            ("a.txt", "第一版\n"),
        ],
        "多状态基线",
        false,
    );
    std::fs::write(root.join("B.txt"), "新增文件\n").expect("写 B.txt");
    std::fs::write(root.join("a.txt"), "第一版\n第二版\n").expect("改 a.txt");
    std::fs::write(root.join("keep.txt"), "原始内容\n改后内容\n").expect("改 keep.txt");
    std::fs::remove_file(root.join("del.txt")).expect("删 del.txt");
    run_git_in(&root, &["mv", "old.txt", "new.txt"]);
    run_git_in(&root, &["add", "-A", "."]);
    run_git_in(&root, &["commit", "-m", "多状态提交"]);
    let hash = rev_parse_head(&root);
    (root, hash)
}

/// 场景 5 夹具仓：单提交 40 文件（虚拟化滚动取材）。
fn temp_repo_many_files(count: usize) -> (PathBuf, String) {
    let files: Vec<(String, String)> = (0..count)
        .map(|ix| (format!("row{ix:02}.txt"), format!("内容 {ix}\n")))
        .collect();
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_str()))
        .collect();
    temp_commit_repo(&refs, "大清单提交", false)
}

/// 场景 8 夹具仓：文本 + 二进制字节文件单提交。
fn temp_repo_with_binary() -> (PathBuf, String) {
    let dir: &'static tempfile::TempDir =
        Box::leak(Box::new(tempfile::tempdir().expect("临时仓目录")));
    let root = dir.path().to_path_buf();
    run_git_in(&root, &["init", "-b", "main"]);
    run_git_in(&root, &["config", "user.email", "walkthrough@example.com"]);
    run_git_in(&root, &["config", "user.name", "走查提交者"]);
    std::fs::write(root.join("text.txt"), "文本内容\n").expect("写 text.txt");
    std::fs::write(root.join("blob.bin"), [0x00u8, 0xFF, 0x7F, 0x80]).expect("写 blob.bin");
    run_git_in(&root, &["add", "."]);
    run_git_in(&root, &["commit", "-m", "二进制走查提交"]);
    let hash = rev_parse_head(&root);
    (root, hash)
}

/// 场景 9 夹具仓：单文件 2.5 万行变更，patch 超 1 MiB 触发读面截断。
fn temp_repo_oversized_patch() -> (PathBuf, String) {
    let mut content = String::new();
    for ix in 0..25_000 {
        content.push_str("line ");
        content.push_str(&ix.to_string());
        content.push_str(" abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz\n");
    }
    temp_commit_repo(&[("big.txt", &content)], "超限 patch 提交", false)
}

/// 点击 collapse-file 按钮注册表中第 index 个（按 y 排序）真实点击。
fn click_collapse_button(index: usize, describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(
            move |_studio: &Entity<Studio>, window: &mut Window, cx: &mut App| {
                let mut buttons = gpui_kit::base::test_support::try_find_all(
                    window,
                    &[],
                    &ElementId::from("collapse-file"),
                )
                .unwrap_or_default();
                buttons.sort_by_key(|entry| (entry.bounds().origin.y, entry.bounds().origin.x));
                let pick = if index == usize::MAX {
                    buttons.len().saturating_sub(1)
                } else {
                    index
                };
                let center = buttons
                    .get(pick)
                    .unwrap_or_else(|| panic!("第 {index} 个 collapse-file 按钮应在场"))
                    .bounds()
                    .center();
                click_at(window, &Anchor::At(center), cx);
            },
        ),
    }
}

/// 场景 4：多状态提交 → 组件默认文件头在场、路径字节序、增删统计（截图取证
/// 状态字与修改不显——组件文件头文本未注册，无可查询锚）。
fn dialog_split_file_headers_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-split-headers",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_multi_state();
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-split";
    Scenario {
        name: "commit-dialog-split-headers",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造多状态 Diff 夹具", &[], || {
                build_dialog_fixture(slug, "cd-s-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                Step::ExpectState(Box::new(|_, window, _| {
                    let labels = collapse_button_paths(window);
                    assert_eq!(
                        labels.len(),
                        5,
                        "五个文件头应各有一个 collapse-file 按钮（实际 {labels:?}）"
                    );
                    let pos = |needle: &str| {
                        labels
                            .iter()
                            .position(|label| label.contains(needle))
                            .unwrap_or_else(|| panic!("{needle} 文件头应在场：{labels:?}"))
                    };
                    // 字节序：B.txt(0x42) < a.txt(0x61) < del.txt < keep.txt < new.txt。
                    let (added, modified, deleted, kept, renamed) = (
                        pos("B.txt"),
                        pos("a.txt"),
                        pos("del.txt"),
                        pos("keep.txt"),
                        pos("new.txt"),
                    );
                    assert!(
                        added < modified
                            && modified < deleted
                            && deleted < kept
                            && kept < renamed,
                        "文件头顺序应为路径字节序（实际 {labels:?}）"
                    );
                    assert!(
                        row_text(window, added).contains('+'),
                        "新增文件头应含增计统计（组件默认渲染）"
                    );
                    assert!(
                        row_text(window, deleted).contains('−'),
                        "删除文件头应含删计统计（U+2212）"
                    );
                })),
                Step::Snapshot("commit-dialog-split-headers"),
            ]);
            steps
        },
    }
}

/// 场景 5：40 文件清单虚拟化滚动，滚到底后末尾文件头可见且可展开。
#[expect(
    clippy::too_many_lines,
    reason = "滚动、可见收敛与展开收敛三段共用同一夹具，单函数保持虚拟化叙事连贯"
)]
fn dialog_virtualized_scroll_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-scroll-bottom",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_many_files(40);
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-scroll";
    Scenario {
        name: "commit-dialog-scroll-bottom",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造大清单 Diff 夹具", &[], || {
                build_dialog_fixture(slug, "cd-x-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                Step::Act {
                    describe: "连续小幅滚轮把 Diff 列表滚到底",
                    action: Box::new(
                        |_studio: &Entity<Studio>, window: &mut Window, cx: &mut App| {
                            let center = window.try_find(eid("cd-diff")).expect("cd-diff 应在场").bounds().center();
                            for _ in 0..40 {
                                window.dispatch_event(
                                    gpui_kit::ScrollEvent {
                                        position: center,
                                        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-60.))),
                                        ..Default::default()
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                                window.render_frame(cx);
                            }
                        },
                    ),
                },
                Step::Settle {
                    describe: "虚拟化列表滚到底（末尾文件头 row39 已绘制）",
                    until: Box::new(|_, window, _| {
                        gpui_kit::base::test_support::try_find_all(
                            window,
                            &[],
                            &ElementId::from("collapse-file"),
                        )
                        .unwrap_or_default()
                        .iter()
                        .any(|entry| {
                            entry.visible()
                                && entry.label().is_some_and(|label| label.contains("row39.txt"))
                        })
                    }),
                },
                Step::Act {
                    describe: "点击末尾文件头 collapse-file（组件命名空间真实点击）",
                    action: Box::new(
                        move |_studio: &Entity<Studio>, window: &mut Window, cx: &mut App| {
                            window
                                .within(("diff-file", 39usize))
                                .click("collapse-file", cx);
                        },
                    ),
                },
                Step::Act {
                    describe: "展开后再滚一段让 row39 内容入视口",
                    action: Box::new(
                        |_studio: &Entity<Studio>, window: &mut Window, cx: &mut App| {
                            let center = window
                                .try_find(eid("cd-diff"))
                                .expect("cd-diff 应在场")
                                .bounds()
                                .center();
                            for _ in 0..10 {
                                window.dispatch_event(
                                    gpui_kit::ScrollEvent {
                                        position: center,
                                        delta: gpui_kit::ScrollDelta::Pixels(point(
                                            px(0.),
                                            px(-60.),
                                        )),
                                        ..Default::default()
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                                window.render_frame(cx);
                            }
                        },
                    ),
                },
                Step::Settle {
                    describe: "末尾文件展开收敛（source 行带 row39 内容）",
                    until: Box::new(|_, window, _| {
                        source_rows(window).iter().any(|text| text.contains("内容 39"))
                    }),
                },
                Step::ExpectState(Box::new(|_, window, _| {
                    assert!(
                        source_rows(window)
                            .iter()
                            .any(|text| text.contains("内容 39")),
                        "滚动到底后末尾文件头应可见且可展开"
                    );
                })),
                Step::Snapshot("commit-dialog-scroll-bottom"),
            ]);
            steps
        },
    }
}

/// 场景 7：默认收起 → collapse-file 展开双栏（行号在场）→ 再点收起（否定+肯定成对）。
fn dialog_fold_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-fold",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_commit_repo(
        &[("sample.txt", "第一行\n第二行\n第三行\n")],
        "折叠走查提交",
        false,
    );
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-fold";
    Scenario {
        name: "commit-dialog-fold",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造折叠夹具", &[], || {
                build_dialog_fixture(slug, "cd-f-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                Step::ExpectState(Box::new(|_, window, _| {
                    assert!(
                        source_rows(window).is_empty(),
                        "默认应全部收起（无 source 行）"
                    );
                })),
                Step::Snapshot("commit-dialog-fold-collapsed"),
                click_collapse_button(0, "点击组件原生 collapse-file 展开"),
                Step::Settle {
                    describe: "展开收敛（source 行在场）",
                    until: Box::new(|_, window, _| !source_rows(window).is_empty()),
                },
                Step::ExpectState(Box::new(|_, window, _| {
                    assert!(
                        window.try_find(cell_id("line", 0)).is_some(),
                        "展开后应有行号列"
                    );
                    assert_eq!(
                        source_rows(window).len(),
                        3,
                        "展开后新侧应有 3 个 source 行"
                    );
                })),
                Step::Snapshot("commit-dialog-fold-open"),
                click_collapse_button(0, "再点 collapse-file 收起"),
                Step::Settle {
                    describe: "收起收敛（source 行复归无命中）",
                    until: Box::new(|_, window, _| source_rows(window).is_empty()),
                },
                Step::Snapshot("commit-dialog-fold-closed"),
            ]);
            steps
        },
    }
}

/// 场景 8：二进制文件展开后组件默认提示在场、无 diff 行。
fn dialog_binary_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-binary",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_with_binary();
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-bin";
    Scenario {
        name: "commit-dialog-binary",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造二进制 Diff 夹具", &[], || {
                build_dialog_fixture(slug, "cd-b2-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                Step::ExpectState(Box::new(|_, window, _| {
                    let labels = collapse_button_paths(window);
                    assert!(
                        labels.first().is_some_and(|label| label.contains("blob.bin")),
                        "blob.bin（字节序在前）文件头应在场（实际 {labels:?}）"
                    );
                })),
                click_collapse_button(0, "展开二进制文件头"),
                Step::Settle {
                    describe: "二进制文件展开收敛（按钮 label 翻转为 Collapse）",
                    until: Box::new(|_, window, _| {
                        collapse_button_paths(window)
                            .first()
                            .is_some_and(|label| label.contains("Collapse blob.bin"))
                    }),
                },
                Step::ExpectState(Box::new(|_, window, _| {
                    assert!(
                        source_rows(window).is_empty(),
                        "二进制文件展开后不得出现 diff 行"
                    );
                    // 组件默认二进制提示（Diff.BinaryChanges）文本未注册：截图取证。
                })),
                Step::Snapshot("commit-dialog-binary"),
            ]);
            steps
        },
    }
}

/// 场景 9：超限 patch → 读面截断标记行按组件默认呈现，与空态文案可区分。
fn dialog_truncation_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-truncation",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_oversized_patch();
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-trunc";
    Scenario {
        name: "commit-dialog-truncation",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造超限 patch 夹具", &[], || {
                build_dialog_fixture(slug, "cd-t-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                click_collapse_button(0, "展开截断文件（标记行在展开内容内）"),
                Step::Settle {
                    describe: "展开收敛（source 行在场）",
                    until: Box::new(|_, window, _| !source_rows(window).is_empty()),
                },
                Step::Act {
                    describe: "滚到 patch 末尾让截断标记行入视口",
                    action: Box::new(
                        |_studio: &Entity<Studio>, window: &mut Window, cx: &mut App| {
                            let center = window
                                .try_find(eid("cd-diff"))
                                .expect("cd-diff 应在场")
                                .bounds()
                                .center();
                            for _ in 0..1200 {
                                window.dispatch_event(
                                    gpui_kit::ScrollEvent {
                                        position: center,
                                        delta: gpui_kit::ScrollDelta::Pixels(point(
                                            px(0.),
                                            px(-500.),
                                        )),
                                        ..Default::default()
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                                window.render_frame(cx);
                            }
                        },
                    ),
                },
                Step::ExpectState(Box::new(|_, window, _| {
                    // 读面把截断标记收进末 hunk，组件按普通 diff 行默认呈现。
                    let rows = source_rows(window);
                    assert!(
                        rows.iter().any(|text| text.contains("…（patch 已截断）")),
                        "截断标记行应在展开内容中可见（组件默认呈现，实际 {rows:?}）"
                    );
                    assert!(
                        window.try_find(eid("cd-empty")).is_none()
                            && window.try_find(eid("cd-retry")).is_none(),
                        "截断呈现不得冒充空态/失败态"
                    );
                })),
                Step::Snapshot("commit-dialog-truncation"),
            ]);
            steps
        },
    }
}

/// 场景 9：改动行底色与上下文行底色肉眼可辨——新侧新增行与上下文行同栏取色，
/// RGB 欧氏距离 ≥ 16（改动行底 = theme.success 12% 叠底）。
fn dialog_diff_contrast_scenario() -> Scenario {
    if !require_git() {
        return Scenario {
            name: "commit-dialog-diff-contrast",
            size: SIZE,
            ignored: true,
            steps: Vec::new(),
        };
    }
    let (repo, commit) = temp_repo_modified_file();
    let commit: &'static str = Box::leak(commit.into_boxed_str());
    let forge_dir: &'static Path = Box::leak(repo.join(".forge").into_boxed_path());
    let worktree: &'static Path = Box::leak(repo.into_boxed_path());
    let slug = "sd-cd-contrast";
    Scenario {
        name: "commit-dialog-diff-contrast",
        size: SIZE,
        ignored: false,
        steps: {
            let mut steps = vec![fixture_act("生产写径构造修改行 Diff 夹具", &[], || {
                build_dialog_fixture(slug, "cd-c-a", commit, forge_dir, worktree);
            })];
            steps.extend(enter_evidence_view(slug));
            steps.extend(vec![
                click("证据行提交 pill", id("sd-ev-commit-0-0-0")),
                settle_commit_loaded(),
                click_collapse_button(0, "点击组件原生 collapse-file 展开"),
                Step::Settle {
                    describe: "展开收敛（新侧新增行在场）",
                    until: Box::new(|_, window, _| {
                        source_rows(window).iter().any(|text| text == "第二行改")
                    }),
                },
                Step::Act {
                    describe: "改动行底色取色：新增行 vs 上下文行",
                    action: Box::new(|_, window, _| expect_diff_contrast(window)),
                },
                Step::Snapshot("commit-dialog-diff-contrast"),
            ]);
            steps
        },
    }
}

/// 新侧同一栏内：新增行（文本「第二行改」）与上下文行（文本「第一行」）行尾右侧空白处取底色，
/// RGB 欧氏距离 ≥ 16 才肉眼可辨。
#[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "像素坐标按渲染比例折算（恒正），截断只影响采样点不影响判据")]
fn expect_diff_contrast(window: &mut Window) {
    let sources = gpui_kit::base::test_support::try_find_all(
        window,
        &[],
        &ElementId::from("source"),
    )
    .unwrap_or_default();
    let Some(added) = sources
        .iter()
        .find(|entry| entry.value() == Some("第二行改"))
        .map(gpui_kit::test::ElementSnapshot::bounds)
    else {
        panic!("展开后应有新增行「第二行改」：{sources:?}");
    };
    let Some(context) = sources
        .iter()
        .find(|entry| {
            entry.value() == Some("第一行")
                && (entry.bounds().origin.x - added.origin.x).abs() <= px(1.)
        })
        .map(gpui_kit::test::ElementSnapshot::bounds)
    else {
        panic!("新侧应有上下文行「第一行」：{sources:?}");
    };
    assert!(
        (added.origin.x - context.origin.x).abs() <= px(1.),
        "取样的两行应在同一栏：added={added:?} context={context:?}"
    );
    let image = window.render_to_image().expect("Diff 取色渲染失败");
    let scale = image.width() as f32 / window.viewport_size().width.as_f32();
    let sample = |bounds: Bounds<Pixels>| -> [u8; 3] {
        let x = (((bounds.origin.x + bounds.size.width).as_f32() + 10.) * scale) as u32;
        let y = ((bounds.origin.y + bounds.size.height / 2.).as_f32() * scale) as u32;
        let pixel = image.get_pixel(x.min(image.width() - 1), y.min(image.height() - 1)).0;
        [pixel[0], pixel[1], pixel[2]]
    };
    let added_bg = sample(added);
    let context_bg = sample(context);
    let squared = (0..3)
        .map(|channel| {
            let delta = i32::from(added_bg[channel]) - i32::from(context_bg[channel]);
            delta * delta
        })
        .sum::<i32>();
    assert!(
        squared >= 16 * 16,
        "新增行底色应与上下文行肉眼可辨（RGB 距离 ≥ 16）：added {added_bg:?} context {context_bg:?} 距离平方 {squared}"
    );
}
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        evidence_pill_scenario(),
        bug_card_pill_scenario(),
        no_hash_scenario(),
        dialog_header_scenario(),
        dialog_split_file_headers_scenario(),
        dialog_virtualized_scroll_scenario(),
        dialog_empty_scenario(),
        dialog_fold_scenario(),
        dialog_binary_scenario(),
        dialog_diff_contrast_scenario(),
        dialog_truncation_scenario(),
        dialog_not_found_scenario(),
        dialog_read_failed_scenario(),
        dialog_loading_dedupe_scenario(),
    ]
}
