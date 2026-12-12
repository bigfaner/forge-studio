//! 命令执行器生产实现真机测试：真实 git 子进程经唯一缝跑通。

use forge_infra::ports::{CommandRunner, SystemRunner};

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(windows)]
fn system_runner_runs_git_through_the_single_seam() {
    let output = SystemRunner
        .run("git", &["--version"], None)
        .expect("git 应可启动并收集输出");
    assert_eq!(output.code, 0);
    assert!(output.stdout.starts_with("git version"));
}
