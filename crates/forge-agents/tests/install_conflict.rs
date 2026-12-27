//! 用户级安装同名技能的冲突留档集成测试：tempdir 作 home_root 并预置用户手改文件，
//! 经 InstallRequest::system 走真实安装，外部命令经 CommandRunner 测试桩注入，
//! 正式路径无测试开关。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use tempfile::TempDir;

use forge_agents::install::{InstallRequest, run};
use forge_agents::{Agent, SKILLS, render_skill_files};

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, 10, 30, 45)
        .single()
        .expect("固定时间应有效")
}

fn user_skill_dir(agent: Agent, home_root: &Path) -> PathBuf {
    agent.definition().install.user.skill_dir.resolve(home_root)
}

#[test]
fn user_scope_install_backs_up_hand_modified_skill_and_reports() {
    let agent = Agent::Antigravity;
    let home = TempDir::new().expect("临时 HOME");
    let project = TempDir::new().expect("临时项目");
    let name = SKILLS[0].0;
    let seeded = user_skill_dir(agent, home.path())
        .join(name)
        .join("SKILL.md");
    fs::create_dir_all(seeded.parent().expect("父目录")).expect("建目录");
    fs::write(&seeded, "用户手改内容\n").expect("种入手改技能");

    let exe = home.path().join("bin").join("forge");
    let request = InstallRequest::system(
        forge_agents::Scope::User,
        home.path(),
        home.path(),
        project.path(),
        &exe,
        None,
        fixed_now(),
        &[],
    );
    let mut lines: Vec<(bool, String)> = Vec::new();
    run(agent, &request, &mut |stdout, line| {
        lines.push((stdout, line.to_owned()));
    })
    .expect("用户级安装应成功");

    let backup_dir = home
        .path()
        .join("backup")
        .join(agent.definition().identity.cli_name)
        .join("2026-12-15T10-30-45Z");
    assert!(
        backup_dir.exists(),
        "用户级安装应在 home_root 下留档冲突技能"
    );
    assert_eq!(
        fs::read_to_string(backup_dir.join("skills").join(name).join("SKILL.md"))
            .expect("留档应存在"),
        "用户手改内容\n",
        "用户手改的旧内容应完整留档"
    );

    let rendered = render_skill_files(agent.definition(), SKILLS[0].1).expect("技能渲染应成功");
    assert_eq!(
        fs::read_to_string(&seeded).expect("新技能应存在"),
        rendered
            .get(Path::new("SKILL.md"))
            .expect("SKILL.md 应在渲染产物中")
            .as_str(),
        "冲突技能应被安装产物替换"
    );
    assert!(
        lines
            .iter()
            .any(|(stdout, line)| *stdout && line.contains(&backup_dir.display().to_string())),
        "安装报告应包含留档路径行：{lines:?}"
    );
}
