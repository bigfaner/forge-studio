//! 真机共库只读锚点：核对运行中 dsh 共库的 task-loop 版本与指纹行与 fixture 常量一致。

mod support;

use std::path::Path;

use forge_db::open_readonly;
use support::{DIGEST_V1, DIGEST_V2, DIGEST_V3, DIGEST_V4, TASK_DOMAIN, digest_rows, version_rows};

const REAL_DB: &str = r"Z:\dsh_desktop_data\harness\forge\db\forge\forge.db";

#[test]
#[ignore = "真机只读取证，仅人手工点名运行"]
fn real_db_task_loop_rows_match_fixture_constants() {
    let conn = open_readonly(Path::new(REAL_DB)).expect("只读打开真实共库");
    let versions = version_rows(&conn, TASK_DOMAIN);
    assert_eq!(
        versions,
        vec![1, 2, 3, 4],
        "真实库 task-loop 版本行与 fixture 期望不一致"
    );
    let digests = digest_rows(&conn, TASK_DOMAIN);
    let expected: Vec<(i64, String)> = vec![
        (1, DIGEST_V1.to_owned()),
        (2, DIGEST_V2.to_owned()),
        (3, DIGEST_V3.to_owned()),
        (4, DIGEST_V4.to_owned()),
    ];
    assert_eq!(
        digests, expected,
        "真实库 task-loop 指纹行与 fixture 期望不一致"
    );
}
