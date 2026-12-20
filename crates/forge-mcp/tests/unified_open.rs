#![cfg(test)]

#[cfg(test)]
mod support;

use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeZone, Utc};
use forge_infra::ports::Clock;
use serde_json::json;

struct AdvancingClock(Mutex<u32>);

impl Clock for AdvancingClock {
    fn now(&self) -> DateTime<Utc> {
        let call = {
            let mut guard = self.0.lock().expect("测试时钟计数锁");
            let call = *guard;
            *guard += 1;
            call
        };
        if call <= 1 {
            Utc.with_ymd_and_hms(2026, 1, 20, 0, 0, 0)
                .single()
                .expect("固定时刻非法")
        } else {
            Utc.with_ymd_and_hms(2026, 3, 5, 0, 0, 0)
                .single()
                .expect("固定时刻非法")
        }
    }
}

fn db_file(forge_home: &std::path::Path) -> std::path::PathBuf {
    forge_home.join("db").join("forge").join("forge.db")
}

fn backup_names(forge_home: &std::path::Path) -> Vec<String> {
    let dir = forge_home.join("db").join("forge");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("库目录读取失败")
        .filter_map(|entry| {
            let name = entry
                .expect("目录项读取失败")
                .file_name()
                .to_string_lossy()
                .into_owned();
            name.contains(".bak-").then_some(name)
        })
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn spec_and_task_tools_share_one_open_with_single_migration_application() {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let forge_home = guard.path().join("forge-home");
    let project_root = guard.path().join("project");
    std::fs::create_dir_all(&project_root).expect("项目根创建失败");

    let task_migrations = forge_task::migrations::task_migrations();
    forge_db::open_database(
        &db_file(&forge_home),
        forge_task::migrations::TASK_DOMAIN,
        &task_migrations[..3],
        "2026-01-20",
    )
    .expect("预建 task 域至 v3 失败");

    let probe = Arc::new(support::TestProbe {
        forge_home: forge_home.clone(),
        cwd: project_root.clone(),
    });
    let deps = forge_mcp::server::ServerDeps {
        expert_probe: support::fixed_expert_probe(&[]),
        probe,
        canonicalize: Arc::new(support::TestCanonicalize),
        runner: Arc::new(support::TestRunner),
        clock: Arc::new(AdvancingClock(Mutex::new(0))),
    };
    let session = support::session_with_deps(guard, forge_home.clone(), project_root.clone(), deps);

    let project = project_root.to_string_lossy().into_owned();
    let _ = support::call_tool(&session, "list_tasks", json!({ "project_path": project }))
        .await
        .expect("list_tasks 应成功");
    let _ = support::call_tool(&session, "list_tasks", json!({ "project_path": project }))
        .await
        .expect("list_tasks 应成功");
    let _ = support::call_tool(&session, "list_specs", json!({ "project_path": project }))
        .await
        .expect("list_specs 应成功");

    let backups = backup_names(&forge_home);
    let v4_backups: Vec<&String> = backups.iter().filter(|n| n.contains("pre-v4")).collect();
    assert_eq!(
        v4_backups.len(),
        1,
        "task v4 迁移备份应只在装配开库时发生一次：{backups:?}"
    );
    assert!(
        v4_backups[0].contains(".bak-2026-01-20-"),
        "v4 备份应取装配开库时刻的日期而非工具调用时刻：{:?}",
        v4_backups[0]
    );
    assert!(
        backups.iter().all(|n| !n.contains("2026-03-05")),
        "后续工具调用不得再触发迁移备份：{backups:?}"
    );

    assert_schema_meta_covers_all_domains(&db_file(&forge_home), task_migrations.len());
}

fn assert_schema_meta_covers_all_domains(db_path: &std::path::Path, task_migration_count: usize) {
    let conn = forge_db::open_readonly(db_path).expect("只读核对开库失败");
    let mut stmt = conn
        .prepare("SELECT domain, version FROM schema_meta ORDER BY domain")
        .expect("schema_meta 查询失败");
    let rows: Vec<(String, u32)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, u32>(1)?)))
        .expect("schema_meta 遍历失败")
        .collect::<Result<_, _>>()
        .expect("schema_meta 行读取失败");
    let spec_top = forge_spec::migrations::spec_migrations()
        .last()
        .expect("spec 迁移链非空")
        .version;
    let mut spec_max = 0;
    let mut task_max = 0;
    let mut dispatch_max = 0;
    let mut project_max = 0;
    for (domain, version) in &rows {
        match domain.as_str() {
            forge_spec::migrations::SPEC_DOMAIN => spec_max = spec_max.max(*version),
            "task-loop" => task_max = task_max.max(*version),
            forge_dispatch::migrations::STUDIO_DOMAIN => dispatch_max = dispatch_max.max(*version),
            forge_project::migrations::PROJECT_DOMAIN => project_max = project_max.max(*version),
            other => panic!("schema_meta 出现未知域：{other}"),
        }
    }
    let project_top = forge_project::migrations::project_migrations()
        .last()
        .expect("project 迁移链非空")
        .version;
    assert_eq!(
        (spec_max, task_max, dispatch_max, project_max),
        (
            spec_top,
            4,
            forge_dispatch::migrations::STUDIO_VERSION_CEILING,
            project_top
        ),
        "两侧工具应看到同一份 schema_meta：{rows:?}"
    );
    let digests: i64 = conn
        .query_row("SELECT COUNT(*) FROM migration_digests", [], |row| {
            row.get(0)
        })
        .expect("migration_digests 计数失败");
    assert_eq!(
        usize::try_from(digests).expect("计数非法"),
        forge_spec::migrations::spec_migrations().len()
            + task_migration_count
            + forge_dispatch::migrations::dispatch_migrations().len()
            + forge_project::migrations::project_migrations().len(),
        "各域指纹应各登记一次"
    );
}
