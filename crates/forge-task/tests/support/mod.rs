#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use forge_db::Migration;
use forge_db::digest_of;

pub(crate) const DIGEST_V1: &str =
    "f94ba6da511fbd8ef8a44567dbacf545d4569dc0438b89ca3e28a8a5450d840c";
pub(crate) const DIGEST_V2: &str =
    "d3cffebe9436c53d58292cef6ff8bff83c9ceeec00e900a072df2c32a0b605f2";
pub(crate) const DIGEST_V3: &str =
    "ff6bc870f2fa3cd58d874d657b721d4a717405751d97723110ec9ddc4de12b3f";
pub(crate) const DIGEST_V4: &str =
    "68c7fd66d108583d096b8041bde7c3ca7a8cc6bb9cab409c152f72e089a04c6f";

pub(crate) const SIX_TABLES: [&str; 6] = [
    "task_tasks",
    "task_edges",
    "task_records",
    "task_settlements",
    "task_checkpoints",
    "task_session_links",
];

pub(crate) const APPEND_ONLY_TRIGGERS: [&str; 6] = [
    "trg_task_settlements_no_update",
    "trg_task_settlements_no_delete",
    "trg_task_checkpoints_no_update",
    "trg_task_checkpoints_no_delete",
    "trg_task_records_no_update",
    "trg_task_records_no_delete",
];

pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}
