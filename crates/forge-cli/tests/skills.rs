//! 拆解技能的分发判据：快照变换逐字节比对、安装落盘、关键文本约束。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::Path;
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs, SKILLS,
    args::{Agent, Scope},
    render::{Host, render_method_text},
};

/// 只让登记路径返回成功，判据焦点在技能文件落点上。
struct NoopRunner;

impl CommandRunner for NoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

/// 测试里的确定性取值：失败即视为用例前置步骤被破坏。
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn some<T>(value: Option<T>) -> T {
    match value {
        Some(v) => v,
        None => unreachable!("前置步骤失败：缺值"),
    }
}

fn install_args(scope: Scope) -> InstallArgs {
    InstallArgs {
        agent: Agent::Claude,
        scope,
        uninstall: false,
    }
}

fn to_tasks() -> &'static str {
    let (_, content) = some(SKILLS.iter().find(|(name, _)| *name == "to-tasks"));
    content
}

/// dsh 技能快照 → 产出文本：剥来源头注释、行尾归一、去掉判例检索一节并顺延节号，其余逐字节照搬。
fn transformed_snapshot(fixture: &str) -> String {
    let header_end = some(fixture.find("-->\n\n")) + 5;
    let dsh = fixture[header_end..].replace("\r\n", "\n");
    let start = some(dsh.find("## 五、判例检索提示"));
    let end = some(dsh.find("## 六、收尾复核"));
    let pruned = format!("{}{}", &dsh[..start], &dsh[end..]);
    pruned
        .replace("## 六、收尾复核", "## 五、收尾复核")
        .replace("## 七、自查清单", "## 六、自查清单")
}

#[test]
fn snapshot_byte_identical_after_transform() {
    let fixture = must(fs::read_to_string(format!(
        "{}/tests/fixture/skills-dsh/to-tasks.md",
        env!("CARGO_MANIFEST_DIR")
    )));
    assert_eq!(to_tasks(), transformed_snapshot(&fixture));
}

#[test]
fn install_writes_to_tasks_alongside_grilling() {
    let home = must(tempdir());
    must(install::run(
        &install_args(Scope::User),
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
    ));

    for (name, content) in SKILLS {
        let file = home
            .path()
            .join(".claude")
            .join("skills")
            .join(name)
            .join("SKILL.md");
        assert_eq!(
            must(fs::read_to_string(&file)),
            must(render_method_text(Host::ClaudeCode, content)),
            "{name} 装出的应是 Claude Code 渲染产物"
        );
    }
}

#[test]
fn only_approved_specs_are_decomposable() {
    assert!(to_tasks().contains(
        "拆解只对 `approved` 态的 spec：`awaiting_approval` 态须先经用户批准，`completed` 态冻结不可拆解"
    ));
}

#[test]
fn every_criterion_lands_verbatim_in_exactly_one_task() {
    assert!(to_tasks().contains("每条 AC 判据原文落到恰好一个任务的 `acceptance_criteria`"));
    assert!(to_tasks().contains("逐字复制——禁转述、缩写、改写"));
}

#[test]
fn case_retrieval_is_absent() {
    assert!(!to_tasks().contains("判例检索"));
}
