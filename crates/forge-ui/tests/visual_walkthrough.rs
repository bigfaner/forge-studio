//! 进程内视觉走查入口：`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`（缺省零开销返回）。`walkthrough` profile 继承 release、opt-level 1、带调试信息：GPUI 需要优化后才能代表真实渲染，但 full release 编译要 15s+，opt-level 1 约 5s 且画面像素等价。

#[path = "visual/harness.rs"]
mod harness;
#[path = "support/project_seed.rs"]
pub mod project_seed;
#[path = "visual/scenarios/mod.rs"]
mod scenarios;

use std::path::PathBuf;

const ISOLATION_MARKER: &str = "FORGE_WALKTHROUGH_ISOLATED";
const WALKTHROUGH_HOME_MARKER: &str = "FORGE_WALKTHROUGH_HOME";

#[cfg(windows)]
const CREATE_DEFAULT_ERROR_MODE: u32 = 0x0400_0000;

#[cfg(test)]
struct WallClock;

#[cfg(test)]
impl forge_infra::ports::Clock for WallClock {
    fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

#[cfg(test)]
fn stub_forge_binary() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .expect("定位测试可执行文件")
        .parent()
        .expect("测试可执行文件所在目录")
        .to_path_buf();
    let forge = exe_dir.join(format!("forge{}", std::env::consts::EXE_SUFFIX));
    if !forge.exists() {
        std::fs::write(&forge, b"").expect("写入 forge 占位可执行文件");
    }
    forge
}

#[cfg(test)]
#[cfg(unix)]
fn write_claude_stub(claude: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(claude, "#!/bin/sh\nexit 1\n").expect("写入 claude 替身脚本");
    std::fs::set_permissions(claude, std::fs::Permissions::from_mode(0o755))
        .expect("设置 claude 替身脚本可执行权限");
}

#[cfg(test)]
#[cfg(windows)]
fn write_claude_stub(claude: &std::path::Path) {
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    if std::fs::hard_link(&exe, claude).is_err() {
        std::fs::copy(&exe, claude).expect("复制测试可执行文件为 claude 替身");
    }
}

#[cfg(test)]
fn stub_claude_dir(home: &std::path::Path) -> PathBuf {
    let dir = home.join("claude-stub");
    std::fs::create_dir_all(&dir).expect("创建 claude 替身目录");
    let claude = dir.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
    if !claude.exists() {
        write_claude_stub(&claude);
    }
    dir
}

#[cfg(test)]
struct TempForgeHome {
    path: PathBuf,
}

#[cfg(test)]
impl TempForgeHome {
    fn create() -> Self {
        let path = std::env::temp_dir().join(format!(
            "forge-walkthrough-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("系统时钟早于 UNIX_EPOCH")
                .as_millis()
        ));
        std::fs::create_dir_all(path.join("db").join("forge")).expect("创建临时库目录");
        forge_compose::open_forge_db(&path, &WallClock).expect("临时 FORGE_HOME 建库失败");
        Self { path }
    }
}

#[expect(
    clippy::expect_used,
    reason = "隔离走查子进程必须显式带临时根标记，缺失即装配错误应立即暴露"
)]
fn assert_forge_home_is_temp_root() {
    let declared = std::env::var_os(WALKTHROUGH_HOME_MARKER)
        .map(PathBuf::from)
        .expect("隔离走查子进程必须带临时根标记");
    let resolved = forge_ui::catalog::forge_home();
    assert_eq!(
        resolved,
        declared,
        "隔离走查解析到的 forge 根回退到了真实根：{} ≠ 临时根 {}",
        resolved.display(),
        declared.display()
    );
}

#[expect(
    clippy::expect_used,
    reason = "走查入口装配失败应立即 panic 暴露，而非静默降级"
)]
#[expect(
    clippy::exit,
    reason = "父进程以子进程退出码结束走查，测试入口无其他返回路径"
)]
fn run_isolated() -> ! {
    // FORGE_VISUAL_PRESEEDED_HOME：调用方预置好的 FORGE_HOME（如真实库的只读拷贝），用后保留。
    let preset = std::env::var_os("FORGE_VISUAL_PRESEEDED_HOME").map(PathBuf::from);
    let temp_home = preset
        .clone()
        .unwrap_or_else(|| TempForgeHome::create().path);
    let claude_stub = stub_claude_dir(&temp_home);
    let exe = std::env::current_exe().expect("定位测试可执行文件");
    let path = std::env::join_paths(std::iter::once(claude_stub).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .expect("拼接替身 PATH");
    let mut command = std::process::Command::new(exe);
    command
        .arg("--run")
        .env(ISOLATION_MARKER, "1")
        .env(WALKTHROUGH_HOME_MARKER, &temp_home)
        .env("FORGE_HOME", &temp_home)
        .env("USERPROFILE", &temp_home)
        .env("HOME", &temp_home)
        .env("PATH", &path);
    // agent 宿主（pi / codex）的 shell 链带 SEM_FAILCRITICALERRORS，会压制子进程 CreateProcess 失败时的硬错误框
    // 致「无系统弹框」假绿：隔离子进程不继承父进程 error mode，从系统默认值起跑。
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_DEFAULT_ERROR_MODE);
    }
    let status = command.status().expect("启动隔离走查子进程");
    if preset.is_none() {
        let _ = std::fs::remove_dir_all(&temp_home);
    }
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(debug_assertions)]
#[expect(
    clippy::panic,
    reason = "走查入口守卫：debug 档位渲染失真，直接拒绝运行并提示正确档位"
)]
fn reject_debug_walkthrough() {
    panic!(
        "走查必须用优化构建：开发用 --profile walkthrough（热态 2s），取证用 --release；debug 下 GPUI 渲染不代表真实画面"
    );
}

#[cfg(not(debug_assertions))]
fn reject_debug_walkthrough() {}

/// 仓库源码树隔离哨兵：走查不得在仓库源码树落任何安装产物。
/// 起跑记 crates/ 下未跟踪清单，收尾对差集——有新增即并入 failures.md 判红。
fn capture_source_tree_untracked() -> std::collections::BTreeSet<String> {
    use std::collections::BTreeSet;
    let Some(repo) = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
    else {
        return BTreeSet::new();
    };
    let Ok(output) = std::process::Command::new("git")
        .args([
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            "crates",
        ])
        .current_dir(repo)
        .output()
    else {
        return BTreeSet::new();
    };
    if !output.status.success() {
        return BTreeSet::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("?? "))
        .map(str::to_owned)
        .collect()
}

#[expect(
    clippy::exit,
    clippy::print_stderr,
    reason = "走查循环结束后进程无其它返回路径，失败须体现在退出码与 stderr"
)]
fn exit_with_failures(count: usize) {
    if count > 0 {
        eprintln!("walkthrough: {count} 个场景失败，见 failures.md");
        std::process::exit(1);
    }
}

#[cfg(windows)]
#[expect(
    clippy::exit,
    reason = "Windows claude 替身通过自复制或硬链充当，识别后须立即非零退出"
)]
fn exit_if_claude_stub() {
    let is_stub = std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().eq_ignore_ascii_case("claude"))
        })
        .unwrap_or(false);
    if is_stub {
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn exit_if_claude_stub() {}

fn main() {
    exit_if_claude_stub();
    let run_requested = std::env::args().any(|arg| arg == "--run");
    if !run_requested {
        return;
    }
    #[cfg(debug_assertions)]
    {
        reject_debug_walkthrough();
    }
    stub_forge_binary();
    if std::env::var_os(ISOLATION_MARKER).is_none() {
        run_isolated();
    }
    assert_forge_home_is_temp_root();
    let only = std::env::var("FORGE_VISUAL_ONLY").ok();
    // 支持逗号分隔点名：单跑绿、全量红的批序依赖需按子批复跑定位。
    let only_names: Option<Vec<&str>> = only
        .as_deref()
        .map(|names| names.split(',').map(str::trim).collect());
    let guard_before = AssemblyCounts::capture();
    assert_assembly_is_side_effect_free(&guard_before);
    let all = scenarios::all();
    let startup_violations = harness::health_check(&harness::output_dir(), &all, &[], &[], None);
    assert!(
        startup_violations.is_empty(),
        "走查健康度核对未通过：{}",
        startup_violations.join("；")
    );
    let (scenarios, _) = all
        .into_iter()
        .partition::<Vec<_>, _>(|scenario| match &only_names {
            Some(names) => names.contains(&scenario.name),
            None => !scenario.ignored,
        });
    let executed: Vec<&'static str> = scenarios.iter().map(|scenario| scenario.name).collect();
    let out = harness::output_dir();
    let run_started = std::time::SystemTime::now();
    let untracked_before = capture_source_tree_untracked();
    harness::write_index(&out, &scenarios);

    gpui_kit::application()
        .with_assets(forge_ui::icons::StudioAssets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            forge_ui::apply_studio_theme(cx);
            cx.spawn(async move |cx| {
                let mut failures = Vec::new();
                for scenario in scenarios {
                    if let Err(message) = harness::run(&scenario, &out, cx).await {
                        failures.push((scenario.name.to_owned(), message));
                    }
                }
                let all = scenarios::all();
                let failed: Vec<String> = failures.iter().map(|(name, _)| name.clone()).collect();
                for message in
                    harness::health_check(&out, &all, &executed, &failed, Some(run_started))
                {
                    failures.push(("harness-health".to_owned(), message));
                }
                let leaked: Vec<String> = capture_source_tree_untracked()
                    .into_iter()
                    .filter(|path| !untracked_before.contains(path))
                    .collect();
                if !leaked.is_empty() {
                    failures.push((
                        "source-tree-sentinel".to_owned(),
                        format!("走查在仓库源码树新增未跟踪文件（安装产物泄漏）：{leaked:?}"),
                    ));
                }
                harness::write_failures(&out, &failures);
                cx.update(|cx| cx.quit());
                exit_with_failures(failures.len());
            })
            .detach();
        });
}

struct AssemblyCounts {
    dispatch_events: i64,
    roadmaps: Vec<String>,
    specs: Vec<String>,
}

impl AssemblyCounts {
    #[expect(
        clippy::expect_used,
        reason = "装配守卫开库失败即走查装配错误，立即 panic 暴露而非静默放行"
    )]
    fn capture() -> Self {
        let home = forge_ui::catalog::forge_home();
        let conn = forge_compose::open_forge_db(&home, &WallClock).expect("装配守卫开库失败");
        let guard = conn.lock().expect("连接锁");
        let dispatch_events: i64 = guard
            .query_row("SELECT COUNT(*) FROM dispatch_events", [], |row| row.get(0))
            .expect("装配守卫计数查询失败");
        let slugs = |table: &str| -> Vec<String> {
            guard
                .prepare(&format!("SELECT slug FROM {table} ORDER BY slug"))
                .expect("装配守卫查询准备失败")
                .query_map([], |row| row.get(0))
                .expect("装配守卫行查询失败")
                .collect::<Result<_, _>>()
                .expect("装配守卫行读取失败")
        };
        Self {
            dispatch_events,
            roadmaps: slugs("spec_roadmaps"),
            specs: slugs("spec_specs"),
        }
    }
}

/// 装配零派发守卫：`scenarios::all()` 在 FORGE_VISUAL_ONLY 过滤之前执行，
/// 装配期任何 attempt 流写入（claim / worker_started）都会把非本场景的
/// 运行工人计入先执行场景的壳徽标读面——
/// 派发夹具一律进 Step::Act，违者在每次走查启动时即红。
/// 装配期同样不得播种规格行（spec_roadmaps / spec_specs）：全场景共享 project_key，
/// 装配期播种会串进先执行场景的左树读面（sd/ov 夹具挤占 tree-rail
/// 树区高度致 settle 不收敛）。project_projects 不在守卫面：项目弹层清单随壳启动
/// 装配，挂载后补种不进清单，走查项目行必须在装配期预置。
fn assert_assembly_is_side_effect_free(before: &AssemblyCounts) {
    assert!(
        scenarios::all()
            .iter()
            .any(|scenario| scenario.name == "shell-rail"),
        "场景清单应含 shell-rail：装配真实发生才有守卫意义"
    );
    let after = AssemblyCounts::capture();
    assert_eq!(
        after.dispatch_events, before.dispatch_events,
        "场景装配不得写 attempt 流：dispatch_events 前后应相等"
    );
    for (table, before, after) in [
        ("spec_roadmaps", &before.roadmaps, &after.roadmaps),
        ("spec_specs", &before.specs, &after.specs),
    ] {
        let seeded: Vec<&String> = after.iter().filter(|slug| !before.contains(slug)).collect();
        assert!(
            seeded.is_empty(),
            "场景装配不得播种业务行：{table} 新增 {seeded:?}，夹具一律进 Step::Act"
        );
    }
}
