//! 本机真实共库只读核对（public-api 真机取证，不进 CI、不进常规 cargo test）。
//!
//! 运行方法：`cargo test -p forge-spec --test real_db_readonly -- --ignored`
//!
//! 只读的原因：库为 WAL 模式且被运行中的 dsh 持有，任何写入或迁移都可能
//! 与 dsh 争用并破坏现场，因此以 `SQLITE_OPEN_READ_ONLY` 打开——连接上
//! 无法执行写语句，也不会应用迁移或回填指纹，开库即取证、取证即退出。

use std::path::Path;

use forge_db::digest_of;
use forge_infra::ports::{FsCanonicalize, SystemRunner};
use forge_infra::project_key::{ProjectKeyDeps, resolve_project_key};
use forge_spec::migrations::{SPEC_DOMAIN, spec_migrations};

/// 真实共库路径：AGENTS.local.md 固化的本机 dsh 数据库。
const REAL_DB: &str = r"Z:\dsh_desktop_data\harness\forge\db\forge\forge.db";

/// forge-studio 主检出路径。
const FORGE_STUDIO_ROOT: &str = r"Z:\project\dsh\forge-studio";

/// 固化期望值：dsh 真实库 spec 域三个指纹（与 tests/support/mod.rs 同源）。
const DIGEST_V1: &str = "ef036e910dbb5c21a345aee7507a50efab7e2ebf64bf641c97b072a6415080bd";
const DIGEST_V2: &str = "5eb65e675b0946aaad710fd2d8d03e2d37aa23e24085e4bbd2d3c61b2d056eae";
const DIGEST_V3: &str = "a1726f335714525c691f4f2951e74c98d018db09623c35f4004471458dc7f272";

/// 固化期望值：dsh 真实库 forge-studio 存量项目键。
const EXPECTED_PROJECT_KEY: &str = "Z-project-dsh-forge-studio@02e715a6";

#[test]
#[ignore = "真机只读取证，仅人手工点名运行"]
fn real_db_spec_digests_match_expected() {
    let conn =
        rusqlite::Connection::open_with_flags(REAL_DB, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("只读打开真实共库");
    let statements = spec_migrations();
    for (idx, want) in [DIGEST_V1, DIGEST_V2, DIGEST_V3].iter().enumerate() {
        let version = i64::try_from(idx + 1).expect("版本号溢出不可能");
        let stored: String = conn
            .query_row(
                "SELECT digest FROM migration_digests WHERE domain = ?1 AND version = ?2",
                rusqlite::params![SPEC_DOMAIN, version],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| panic!("读真实库 spec v{version} 指纹失败: {e}"));
        let current = digest_of(&statements[idx].statements);
        assert_eq!(&stored, want, "真实库 spec v{version} 指纹与固化期望不一致");
        assert_eq!(&current, want, "当前语句集 v{version} 指纹与固化期望不一致");
    }
}

#[test]
#[ignore = "真机只读取证，仅人手工点名运行"]
fn real_db_project_key_matches_derived() {
    let conn =
        rusqlite::Connection::open_with_flags(REAL_DB, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("只读打开真实共库");
    let deps = ProjectKeyDeps {
        canonicalize: &FsCanonicalize,
        runner: &SystemRunner,
    };
    let resolution =
        resolve_project_key(Path::new(FORGE_STUDIO_ROOT), &deps).expect("forge-studio 项目键派生");
    assert!(
        !resolution.rolled_up,
        "forge-studio 是主检出，不应经 worktree 归拢"
    );
    let mut stmt = conn
        .prepare("SELECT DISTINCT project_key FROM spec_specs")
        .expect("prepare project_key 查询");
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query project_key");
    let stored: Vec<String> = rows.filter_map(Result::ok).collect();
    assert!(
        stored.iter().any(|key| key == EXPECTED_PROJECT_KEY),
        "存量 project_key 里没有期望键 {EXPECTED_PROJECT_KEY}（存量：{stored:?}）"
    );
    assert_eq!(resolution.key, EXPECTED_PROJECT_KEY, "派生键与存量键不一致");
}
