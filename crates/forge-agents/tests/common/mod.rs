//! tempdir 装盘夹具：install::run 经替身命令执行器（拒绝执行）在临时目录写盘，
//! 供读面与视图测试共用；夹具失败即测试失败，用 expect 直接上抛。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};

use forge_agents::{Agent, Scope, install::InstallRequest, install::run};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};

pub(crate) const EAGER_TOOLS: &[&str] = &["alpha", "beta"];

pub(crate) struct RefuseRunner;

impl CommandRunner for RefuseRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "读面测试不得发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

pub(crate) fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 17, 8, 0, 0)
        .single()
        .expect("固定时间应有效")
}

pub(crate) fn drive(
    agent: Agent,
    scope: Scope,
    uninstall: bool,
    home: &Path,
    project: &Path,
    exe: &Path,
) {
    let runner = RefuseRunner;
    let request = InstallRequest {
        scope,
        uninstall,
        forge_home: home,
        home_root: home,
        project_root: project,
        exe,
        runner: &runner,
        claude_command: None,
        now_utc: fixed_now(),
        eager_tool_names: EAGER_TOOLS,
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    run(agent, &request, &mut |_, _| {}).expect("安装/卸载应成功");
}
