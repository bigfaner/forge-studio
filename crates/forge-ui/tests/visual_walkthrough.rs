//! 进程内视觉走查入口：`cargo test -p forge-ui --profile walkthrough --test visual_walkthrough -- --run`（缺省零开销返回）。`walkthrough` profile 继承 release、opt-level 1、带调试信息：GPUI 需要优化后才能代表真实渲染，但 full release 编译要 15s+，opt-level 1 约 5s 且画面像素等价。

#[path = "visual/harness.rs"]
mod harness;
#[path = "visual/scenarios.rs"]
mod scenarios;

use std::path::PathBuf;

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
fn main() {
    let run_requested = std::env::args().any(|arg| arg == "--run");
    if !run_requested {
        return;
    }
    #[cfg(debug_assertions)]
    {
        reject_debug_walkthrough();
    }
    stub_forge_binary();
    let only = std::env::var("FORGE_VISUAL_ONLY").ok();
    let mut scenarios = scenarios::all();
    if let Some(only) = only {
        scenarios.retain(|scenario| scenario.name == only);
    }
    let out = harness::output_dir();
    harness::write_index(&out, &scenarios);

    gpui_kit::application()
        .with_assets(forge_ui::icons::StudioAssets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            forge_ui::apply_studio_theme(cx);
            cx.spawn(async move |cx| {
                for scenario in scenarios {
                    harness::run(&scenario, &out, cx).await;
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
