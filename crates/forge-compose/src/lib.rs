//! 建库入口：forge 根定位与共享库打开的唯一装配点，forge-mcp / forge-cli / forge-ui 只消费。

pub use forge_infra::forge_home;

use std::path::Path;

use forge_db::OpenError;
use forge_infra::ports::Clock;

pub fn open_forge_db_readonly(forge_root: &Path) -> Result<forge_db::SharedConn, OpenError> {
    let file = forge_root.join("db").join("forge").join("forge.db");
    let conn = forge_db::open_readonly(&file)?;
    conn.busy_timeout(std::time::Duration::from_millis(forge_db::BUSY_TIMEOUT_MS))?;
    Ok(std::sync::Arc::new(std::sync::Mutex::new(conn)))
}

pub fn open_forge_db(
    forge_root: &Path,
    clock: &dyn Clock,
) -> Result<forge_db::SharedConn, OpenError> {
    let file = forge_root.join("db").join("forge").join("forge.db");
    let backup_date = clock.now().format("%Y-%m-%d").to_string();
    let spec_migrations = forge_spec::migrations::spec_migrations();
    let task_migrations = forge_task::migrations::task_migrations();
    let dispatch_migrations = forge_dispatch::migrations::dispatch_migrations();
    let project_migrations = forge_project::migrations::project_migrations();
    let domains = [
        (
            forge_spec::migrations::SPEC_DOMAIN,
            spec_migrations.as_slice(),
        ),
        (
            forge_task::migrations::TASK_DOMAIN,
            task_migrations.as_slice(),
        ),
        (
            forge_dispatch::migrations::STUDIO_DOMAIN,
            dispatch_migrations.as_slice(),
        ),
        (
            forge_project::migrations::PROJECT_DOMAIN,
            project_migrations.as_slice(),
        ),
    ];
    forge_db::open_shared(&file, &domains, &backup_date)
}
