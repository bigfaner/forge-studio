//! forge-studio 域迁移语句正本（v1 六条逐字照 task-dispatch 设计 2.1，v2 只追加 timeline 取证索引，v3 是 dsh-desktop 共库已应用的领取索引，语句须与真实库指纹逐字一致），文本漂移即指纹漂移；
//! PRAGMA 与 `schema_meta`/`migration_digests` 机制表由 forge-db 开库机制承担，不入迁移语句。

use forge_db::Migration;

pub const STUDIO_DOMAIN: &str = "forge-studio";

pub const STUDIO_VERSION_CEILING: u32 = 3;

const V1_STATEMENTS: [&str; 6] = [
    "CREATE TABLE dispatch_events (
    seq          INTEGER PRIMARY KEY,
    id           TEXT NOT NULL UNIQUE,
    project_key  TEXT NOT NULL,
    slug         TEXT,
    stream       TEXT NOT NULL
                 CONSTRAINT ck_dispatch_events_stream CHECK (stream IN (
                   'run', 'attempt', 'triage', 'schedule', 'progress', 'escalation'
                 )),
    event_type   TEXT NOT NULL,
    entity_id    TEXT,
    session_id   TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}'
                 CONSTRAINT ck_dispatch_events_payload CHECK (json_valid(payload_json)),
    created_at   TEXT NOT NULL,
    CONSTRAINT ck_dispatch_events_slug CHECK (
      (stream = 'schedule' AND slug IS NULL)
      OR (stream <> 'schedule' AND slug IS NOT NULL AND length(slug) > 0)
    )
)",
    "CREATE INDEX idx_dispatch_events_scope
    ON dispatch_events(project_key, stream, slug, seq)",
    "CREATE INDEX idx_dispatch_events_session
    ON dispatch_events(session_id, stream, seq)
    WHERE session_id IS NOT NULL",
    "CREATE INDEX idx_dispatch_events_entity
    ON dispatch_events(project_key, stream, entity_id, seq)
    WHERE entity_id IS NOT NULL",
    "CREATE TRIGGER trg_dispatch_events_no_update BEFORE UPDATE ON dispatch_events
BEGIN SELECT RAISE(ABORT, 'dispatch_events: append-only violation (update)'); END",
    "CREATE TRIGGER trg_dispatch_events_no_delete BEFORE DELETE ON dispatch_events
BEGIN SELECT RAISE(ABORT, 'dispatch_events: append-only violation (delete)'); END",
];

const V2_STATEMENTS: [&str; 1] = ["CREATE INDEX idx_dispatch_events_timeline
    ON dispatch_events(project_key, created_at, id)"];

const V3_STATEMENTS: [&str; 1] = ["CREATE INDEX idx_dispatch_events_attempt_claimed
    ON dispatch_events(project_key, slug, seq DESC)
    WHERE stream = 'attempt' AND event_type = 'attempt.claimed'"];

/// 真实共库 `migration_digests(domain='forge-studio', version=3)` 的指纹。
pub const STUDIO_V3_DIGEST: &str =
    "f57d36667f43501151d1cb1604e49f6c480af5f57542295e40c4b77a0d7489ea";

#[must_use]
pub fn dispatch_migrations() -> Vec<Migration> {
    let statements = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect();
    vec![
        Migration {
            version: 1,
            statements: statements(&V1_STATEMENTS),
        },
        Migration {
            version: 2,
            statements: statements(&V2_STATEMENTS),
        },
        Migration {
            version: 3,
            statements: statements(&V3_STATEMENTS),
        },
    ]
}
