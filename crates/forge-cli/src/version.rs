use std::process::ExitCode;

use clap::Parser;

#[derive(Debug, Parser)]
pub(crate) struct VersionArgs;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

#[expect(
    clippy::print_stdout,
    reason = "version 子命令的唯一契约输出就是向 stdout 打一行版本号"
)]
pub(crate) fn run(_args: &VersionArgs) -> ExitCode {
    println!("{VERSION}");
    ExitCode::SUCCESS
}
