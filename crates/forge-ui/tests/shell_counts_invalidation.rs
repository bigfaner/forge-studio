//! 集成断言：真实临时库 + 进程内壳 —— 壳计数只在写径失效后重读一次，
//! 挂壳静置 5 s 不重读；spec 流转至待验收（待裁决四行口径）后重读恰 +1。
//!
//! 计数数据源：读模型 `shell_status`（studio-read-faces G4 接入切换）。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use forge_infra::ports::Clock;
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::service::SpecService;
use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};
use forge_ui::{
    CountsLoader, ProjectCountsLoader, ShellStatus, Studio, load_shell_counts, production_reader,
    shell_project_counts, stderr_diag_sink,
};
use gpui_kit::AppContext as _;

#[path = "support/project_seed.rs"]
mod project_seed;

use project_seed::seed_project_row;

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<Utc> {
        Utc::now()
    }
}

fn counting_real_loader(calls: &Arc<AtomicU64>, root: Arc<tempfile::TempDir>) -> CountsLoader {
    let calls = Arc::clone(calls);
    Arc::new(move |_, _| {
        calls.fetch_add(1, Ordering::SeqCst);
        load_shell_counts(
            root.path(),
            &production_reader(root.path()),
            stderr_diag_sink(),
        )
    })
}

/// 单项目计数读入口：同一临时库上的 shell_project_counts，带调用计数。
fn counting_project_loader(
    calls: &Arc<AtomicU64>,
    root: Arc<tempfile::TempDir>,
) -> ProjectCountsLoader {
    let calls = Arc::clone(calls);
    Arc::new(move |_, key| {
        calls.fetch_add(1, Ordering::SeqCst);
        shell_project_counts(&production_reader(root.path()), key)
    })
}

/// 夹具：临时库 + 种子项目 + 一个 draft spec。
#[cfg(test)]
fn fixture(home: &Path) -> (SpecService, FsDocWriter) {
    let conn = forge_compose::open_forge_db(home, &WallClock).expect("建临时库");
    let specs = SpecService::from_shared(Arc::clone(&conn));
    seed_project_row(home, "invalidation", "invalidation", "失效集成项目");
    let writer = FsDocWriter {
        project_root: home.join("project"),
    };
    specs
        .create_spec(
            &CreateSpecInput {
                project_key: "invalidation".to_owned(),
                slug: "invalidation-spec".to_owned(),
                title: "失效集成规格".to_owned(),
                tiers: None,
                goals: vec![GoalInput {
                    title: "G".to_owned(),
                    brief: None,
                    acs: vec!["失效集成 AC".to_owned()],
                }],
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            &writer,
            WallClock.now(),
        )
        .expect("建 draft spec");
    (specs, writer)
}

#[gpui_kit::test]
fn shell_counts_reload_only_on_write_path_invalidation(cx: &mut gpui_kit::TestAppContext) {
    let home = Arc::new(tempfile::tempdir().expect("临时 FORGE_HOME"));
    let (specs, writer) = fixture(home.path());

    let calls = Arc::new(AtomicU64::new(0));
    let project_calls = Arc::new(AtomicU64::new(0));
    let loader = counting_real_loader(&calls, Arc::clone(&home));
    let project_loader = counting_project_loader(&project_calls, Arc::clone(&home));
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut entity = None;
    let window = cx.add_window(|_, cx| {
        let studio = Studio::with_loaders(
            loader,
            Arc::new(|root, reader| {
                forge_ui::studio_read::list_projects(root, &reader, stderr_diag_sink())
            }),
            project_loader,
            cx,
        );
        entity = Some(cx.entity());
        studio
    });
    let studio = entity.expect("壳实体应在开窗时构造");
    cx.run_until_parked();
    studio_assert(&studio, cx, |studio, cx| {
        assert_eq!(studio.reload_count(), 1, "挂壳首屏读一次");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(studio.counts().pending, 0, "draft spec 不计入待裁决");
        studio.switch_project("invalidation", cx);
    });
    cx.run_until_parked();
    studio_assert(&studio, cx, |studio, _| {
        assert_eq!(studio.reload_count(), 2, "项目切换整体重读一次");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(studio.project_key(), Some("invalidation"), "当前项目已选中");
    });

    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("渲染失败");
    studio_assert(&studio, cx, |studio, _| {
        assert_eq!(
            studio.reload_count(),
            2,
            "挂壳静置 5 s：无定时器无周期刷新，重读数不变"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(project_calls.load(Ordering::SeqCst), 0, "静置零单项目读");
    });

    for to in [
        SpecStatus::AwaitingApproval,
        SpecStatus::Approved,
        SpecStatus::InProgress,
        SpecStatus::AwaitingAcceptance,
    ] {
        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: "invalidation".to_owned(),
                    slug: "invalidation-spec".to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                WallClock.now(),
            )
            .expect("流转 spec：draft → … → awaiting_acceptance");
    }

    studio_assert(&studio, cx, |studio, cx| {
        studio.invalidate(ShellStatus::Pending, cx);
    });
    cx.run_until_parked();
    studio_assert(&studio, cx, |studio, _| {
        assert_eq!(studio.reload_count(), 3, "一次写径失效恰触发一次单项目重读");
        assert_eq!(
            project_calls.load(Ordering::SeqCst),
            1,
            "失效走单项目读（shell_project_counts），恰一次"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "精确失效不触发聚合计数整块重读"
        );
        assert_eq!(studio.counts().pending, 1, "待验收 spec 计入待裁决");
    });
}

fn studio_assert(
    studio: &gpui_kit::Entity<Studio>,
    cx: &mut gpui_kit::TestAppContext,
    assert: impl FnOnce(&mut Studio, &mut gpui_kit::Context<Studio>),
) {
    studio.update(cx, assert);
}
