//! 真机共库只读锚点：核对运行中 dsh 共库的 project 域版本行、指纹行与四表列快照与常量一致。

mod support;

use std::path::Path;

use forge_db::open_readonly;
use support::{
    DIGEST_V1, DIGEST_V2, PROJECT_TABLES, digest_rows, expected_columns_of, expected_digest_rows,
    table_columns, version_rows,
};

const REAL_DB: &str = r"Z:\dsh_desktop_data\harness\forge\db\forge\forge.db";

#[test]
#[ignore = "真机只读取证，仅人手工点名运行"]
fn real_db_project_domain_rows_and_columns_match_fixture_constants() {
    let conn = open_readonly(Path::new(REAL_DB)).expect("只读打开真实共库");
    let versions = version_rows(&conn, "project");
    assert_eq!(
        versions,
        vec![1, 2],
        "真实库 project 域版本行与 fixture 期望不一致"
    );
    let digests = digest_rows(&conn, "project");
    assert_eq!(
        digests,
        expected_digest_rows(),
        "真实库 project 域指纹行与 fixture 期望不一致（DIGEST_V1={DIGEST_V1}, DIGEST_V2={DIGEST_V2}）"
    );
    for table in PROJECT_TABLES {
        let columns = table_columns(&conn, table);
        assert_eq!(
            columns,
            expected_columns_of(table),
            "真实库 {table} 列快照与 fixture 期望不一致"
        );
    }
}
