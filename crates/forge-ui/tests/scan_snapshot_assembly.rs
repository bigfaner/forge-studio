//! 集成断言：页面装配期两级扫描进后台 Task，装配完成后页状态快照在场——
//! skills / experts 页快照含夹具条目，render 与事件处理器只读快照零读盘。
//!
//! 走隔离子进程模式（同 experts_page::tests 路由单测）：runner 进程持临时
//! FORGE_HOME 起子进程执行内层 `#[gpui_kit::test]`，避免测试进程共享真实环境。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具与断言：expect 失败即测试失败"
)]

use forge_agents::capabilities;
use forge_infra::ports::Clock;
use forge_ui::pages::PageSeed;
use gpui_kit::{AppContext as _, IntoElement};

const ISOLATION_MARKER: &str = "FORGE_SCAN_SNAPSHOT_ISOLATED";

const INNER_TESTS: [&str; 2] = [
    "skills_page_snapshot_ready_after_assembly",
    "experts_page_snapshot_ready_after_assembly",
];

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

fn temp_forge_home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("home tempdir");
    std::fs::create_dir_all(dir.path().join("db").join("forge")).expect("创建临时库目录");
    forge_compose::open_forge_db(dir.path(), &WallClock).expect("临时 FORGE_HOME 建库失败");
    dir
}

fn seed_custom_skill(home: &std::path::Path, name: &str) {
    capabilities::create_skill(home, name).expect("新建技能正本");
    capabilities::save_skill(home, name, &{
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            std::path::PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 快照装配\n---\n\n正文").into_bytes(),
        );
        files
    })
    .expect("写入技能正本");
}

fn seed_custom_expert(home: &std::path::Path, name: &str) {
    capabilities::create_expert(home, name).expect("新建专家正本");
    capabilities::save_expert(
        home,
        name,
        &format!("---\nname: {name}\ndescription: 快照装配\n---\n\n正文"),
    )
    .expect("写入专家正本");
}

#[test]
fn snapshot_assembly_runs_in_isolated_process() {
    let home = temp_forge_home();
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    for name in INNER_TESTS {
        let status = std::process::Command::new(&exe)
            .arg("--exact")
            .arg(name)
            .arg("--nocapture")
            .env(ISOLATION_MARKER, "1")
            .env("FORGE_HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("HOME", home.path())
            .status()
            .expect("启动隔离子进程");
        assert!(status.success(), "快照装配集成测试 {name} 在隔离进程内失败");
    }
}

fn require_isolated() -> bool {
    std::env::var_os(ISOLATION_MARKER).is_some()
}

/// 空探针视图：仅持有页面实体供 read_with 断言。
struct SnapshotProbe<V> {
    _page: gpui_kit::Entity<V>,
}

impl<V: 'static> gpui_kit::Render for SnapshotProbe<V> {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        gpui_kit::component::v_flex().into_any_element()
    }
}

#[gpui_kit::test]
fn skills_page_snapshot_ready_after_assembly(cx: &mut gpui_kit::TestAppContext) {
    if !require_isolated() {
        return;
    }
    let _home = temp_forge_home();
    let home = forge_ui::catalog::forge_home();
    seed_custom_skill(&home, "snapshot-skill");

    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut page = None;
    cx.add_window(|window, cx| {
        let entity = forge_ui::skills_page::build(
            window,
            cx,
            &PageSeed {
                selection: Some("snapshot-skill".to_string()),
                ..PageSeed::default()
            },
        );
        let probe = cx.new(|_| SnapshotProbe {
            _page: entity.clone(),
        });
        page = Some(entity);
        gpui_kit::component::Root::new(probe, window, cx)
    });
    let page = page.expect("页面实体应在开窗时构造");
    cx.run_until_parked();

    let (names, selected, scan_ready) = page.read_with(cx, |page, _| {
        (
            page.scan_entries()
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>(),
            page.state().selected.clone(),
            page.scan_is_ready(),
        )
    });
    assert!(scan_ready, "装配完成后扫描快照应为 Ready");
    assert!(
        names.iter().any(|name| name == "snapshot-skill"),
        "快照应含夹具技能：{names:?}"
    );
    assert_eq!(
        selected.as_deref(),
        Some("snapshot-skill"),
        "种子选中项在快照就绪后应用"
    );
}

#[gpui_kit::test]
fn experts_page_snapshot_ready_after_assembly(cx: &mut gpui_kit::TestAppContext) {
    if !require_isolated() {
        return;
    }
    let _home = temp_forge_home();
    let home = forge_ui::catalog::forge_home();
    seed_custom_expert(&home, "snapshot-expert");

    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let mut page = None;
    cx.add_window(|window, cx| {
        let entity = forge_ui::experts_page::build(
            window,
            cx,
            &PageSeed {
                selection: Some("snapshot-expert".to_string()),
                ..PageSeed::default()
            },
        );
        let probe = cx.new(|_| SnapshotProbe {
            _page: entity.clone(),
        });
        page = Some(entity);
        gpui_kit::component::Root::new(probe, window, cx)
    });
    let page = page.expect("页面实体应在开窗时构造");
    cx.run_until_parked();

    let (names, selected, scan_ready) = page.read_with(cx, |page, _| {
        (
            page.scan_entries()
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>(),
            page.state().selected.clone(),
            page.scan_is_ready(),
        )
    });
    assert!(scan_ready, "装配完成后扫描快照应为 Ready");
    assert!(
        names.iter().any(|name| name == "snapshot-expert"),
        "快照应含夹具专家：{names:?}"
    );
    assert_eq!(
        selected.as_deref(),
        Some("snapshot-expert"),
        "种子选中项在快照就绪后应用"
    );
}
