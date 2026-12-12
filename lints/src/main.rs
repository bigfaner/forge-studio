//! 运行架构与代码规范的检查，违规时以非零退出码结束。
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[allow(clippy::print_stdout, clippy::print_stderr)]
fn main() -> ExitCode {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some(root) = root.parent().map(Path::to_path_buf) else {
        eprintln!("找不到仓库根目录");
        return ExitCode::FAILURE;
    };
    run(&root)
}

#[allow(clippy::print_stdout, clippy::print_stderr)]
fn run(root: &Path) -> ExitCode {
    let crates = root.join("crates");
    if !crates.is_dir() {
        println!(
            "SKIP {}: 仓库里还没有 crates/ 目录",
            forge_lints::BOUNDARIES
        );
        println!("SKIP {}: 仓库里还没有 crates/ 目录", forge_lints::SOURCES);
        return ExitCode::SUCCESS;
    }
    let mut violations = forge_lints::check_crate_boundaries(&crates);
    violations.extend(forge_lints::check_sources(&crates));
    if violations.is_empty() {
        println!("PASS {}", forge_lints::BOUNDARIES);
        println!("PASS {}", forge_lints::SOURCES);
        return ExitCode::SUCCESS;
    }
    for v in &violations {
        println!("FAIL {} {}", v.rule, v.detail);
    }
    println!("FAILED: {} 处违规", violations.len());
    ExitCode::FAILURE
}
