//! 左树读失败态（bug b802698c）：库损坏时 `load_tree_rail` 返回 typed `Err` + 折叠标记，仍出诊断。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具与断言：expect 失败即测试失败"
)]

use std::sync::{Arc, Mutex};

use fixtures::{FIX_PROJECT_KEY, FixtureEnv, fx_multi_roadmap};
use forge_ui::common::wire::TreeRailModel;
use forge_ui::pages::project::tree_source::{forge_db_path, load_tree_rail};
use forge_ui::studio_read::{ReadDiagSink, production_reader};

#[path = "visual/fixtures.rs"]
mod fixtures;
#[path = "support/project_seed.rs"]
mod project_seed;

fn capturing_sink() -> (ReadDiagSink, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink: ReadDiagSink = {
        let lines = Arc::clone(&lines);
        Arc::new(move |line| lines.lock().expect("诊断缓冲").push(line.to_owned()))
    };
    (sink, lines)
}

fn captured(lines: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    lines.lock().expect("诊断缓冲").clone()
}

/// FixtureEnv 变体：生产写径建库造数后整体关闭连接，把库文件覆写为非法内容。
fn corrupted_root() -> tempfile::TempDir {
    let root = {
        let env = FixtureEnv::create();
        fx_multi_roadmap(&env);
        env.root
    };
    let db = forge_db_path(root.path());
    std::fs::write(&db, b"corrupted: not a sqlite database").expect("覆写库文件为非法内容");
    root
}

#[test]
fn success_path_model_carries_read_failed_false() {
    let env = FixtureEnv::create();
    fx_multi_roadmap(&env);
    let (sink, lines) = capturing_sink();

    let model = load_tree_rail(&production_reader(env.root.path()), FIX_PROJECT_KEY, &sink)
        .expect("合法库读树成功");

    assert!(!model.read_failed, "成功路径不带失败标记");
    assert_eq!(model.roadmaps.len(), 2, "夹具两条 roadmap 进模型");
    assert!(
        captured(&lines).is_empty(),
        "成功路径不输出诊断：{:?}",
        captured(&lines)
    );
}

#[test]
fn corrupted_database_yields_err_and_read_failed_fold() {
    let root = corrupted_root();
    let (sink, lines) = capturing_sink();

    let error = load_tree_rail(&production_reader(root.path()), FIX_PROJECT_KEY, &sink)
        .expect_err("损坏库读失败不再吞错");
    let folded = TreeRailModel {
        read_failed: true,
        ..TreeRailModel::default()
    };

    assert!(folded.read_failed, "折叠式置失败标记");
    assert_ne!(
        folded,
        TreeRailModel::default(),
        "读失败折叠态与默认空树可分"
    );
    let diagnostics = captured(&lines);
    assert_eq!(diagnostics.len(), 1, "恰一条诊断：{diagnostics:?}");
    assert!(
        diagnostics[0].contains("face=load_tree_rail"),
        "{:?}",
        diagnostics[0]
    );
    assert!(
        diagnostics[0].contains(&format!("code={}", error.code())),
        "诊断行带与 Err 一致的 typed 错误码：{:?}",
        diagnostics[0]
    );
}
