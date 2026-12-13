//! task 域迁移语句正本与域锚。
//!
//! v1→v4 语句文本原样取自参照 `plugins/task-loop/host/db/migrations/version-{1,2,3,4}.ts`
//! （dsh-forge@91a4736d），逐字节一致——指纹 = SHA-256(JSON.stringify(语句数组))，
//! 文本漂移即指纹漂移。v2 整表重建、v3 加 expert 列、v4 档位列改名换算旧值。
//! PRAGMA 与机制表 `schema_meta`/`migration_digests` 由 forge-db 的开库机制承担，
//! 不入迁移语句；版本行与指纹行落在 `(domain='task-loop', version)` 上。

use std::path::Path;

use forge_db::Migration;

use crate::errors::TaskError;

/// 分域版本线锚：版本行与指纹行都落在 `(domain='task-loop', version)` 上。
pub const TASK_DOMAIN: &str = "task-loop";

/// task 域迁移版本上限：本域库版本高于此值即拒绝打开。
pub const TASK_VERSION_CEILING: u32 = 4;

const V1_STATEMENTS: [&str; 21] = [
    "CREATE TABLE task_tasks (
    id              TEXT PRIMARY KEY,                      -- 纯 UUID（写入点 addTask/batchAddTasks 生成；业务唯一由 uq_task_tasks_project_slug_local 承担）
    slug            TEXT NOT NULL,                         -- 容器键（通用执行容器，无容器主表）
    local_id        TEXT NOT NULL,
    title           TEXT NOT NULL,
    task_type       TEXT NOT NULL,
    task_status     TEXT NOT NULL DEFAULT 'pending'
                    CONSTRAINT ck_task_tasks_status CHECK (task_status IN
                      ('pending', 'in_progress', 'completed', 'blocked',
                       'suspended', 'interrupted', 'skipped', 'rejected')),
    brief           TEXT,                                  -- 任务简报正文内容源（worker 简报 TITLE 后裸文本段）
    ac_json         TEXT,                                  -- AC 承担面（任务定义侧清单）——task 唯一验收承接面
    priority        TEXT CONSTRAINT ck_task_tasks_priority CHECK (priority IN ('P0', 'P1', 'P2')),
    estimated_time  TEXT,                                  -- 未来 UI 消费预留；当前读取面 = list/query 卡片透传
    scope_json      TEXT,                                  -- 受影响文件范围（结构化对象 JSON）
    context_json    TEXT,                                  -- 附加上下文注入（KEY=VALUE JSON）
    fix_of_task_id  TEXT REFERENCES task_tasks(id),        -- fix 链前驱（域内 FK 可空）——fix 判别单源
    breaking        INTEGER NOT NULL DEFAULT 0
                    CONSTRAINT ck_task_tasks_breaking CHECK (breaking IN (0, 1)),
    coverage_threshold REAL,                               -- 验收阈值期望值（0–1；实测面在 settlements gate_coverage）
    complexity      TEXT NOT NULL DEFAULT 'medium'
                    CONSTRAINT ck_task_tasks_complexity CHECK (complexity IN ('low', 'medium', 'high')),
    project_key       TEXT NOT NULL,                       -- 行级归属键（cwd 纯函数派生，无 default）
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    CONSTRAINT uq_task_tasks_project_slug_local UNIQUE (project_key, slug, local_id)
)",
    "CREATE INDEX idx_task_tasks_container ON task_tasks(project_key, slug, task_status)",
    "CREATE INDEX idx_task_tasks_fix       ON task_tasks(fix_of_task_id)",
    "CREATE TABLE task_settlements (
    id            TEXT PRIMARY KEY,                        -- 定位键（纯 UUID）——全局单调性由 (created_at, seq) 承担，id 仅 tiebreaker
    task_id       TEXT NOT NULL REFERENCES task_tasks(id), -- 任务定位；归属/容器维度经 JOIN tasks 传导
    seq           INTEGER NOT NULL,                        -- 同 task_id 链内单调递增
    fix_root_id   TEXT,                                    -- fix 链身份列：链首结算行 id（可空 = 非 fix 链）
    result        TEXT NOT NULL CONSTRAINT ck_task_settle_result
                    CHECK (result IN ('success', 'blocked')),
    ac_results_json TEXT NOT NULL DEFAULT '[]',            -- AC 核销快照（[{criterion, met, evidence?}] 单列同位）
    commit_hash   TEXT,                                    -- fix density 口径消费列
    evidence_json TEXT,                                    -- submit 全语义载荷终态聚合（success/blocked 两形同构）
    created_at    TEXT NOT NULL                            -- 原结算时戳
)",
    "CREATE UNIQUE INDEX uq_task_settle_seq ON task_settlements(task_id, seq)",
    "CREATE TRIGGER trg_task_settlements_no_update BEFORE UPDATE ON task_settlements
BEGIN SELECT RAISE(ABORT, 'task_settlements: append-only violation (update)'); END",
    "CREATE TRIGGER trg_task_settlements_no_delete BEFORE DELETE ON task_settlements
BEGIN SELECT RAISE(ABORT, 'task_settlements: append-only violation (delete)'); END",
    "CREATE TABLE task_checkpoints (
    id                    TEXT PRIMARY KEY,                -- 纯 UUID（定位键）
    project_key             TEXT NOT NULL,
    slug        TEXT NOT NULL,                             -- 弱引用锚，零 FK
    mark                  TEXT NOT NULL
                          CONSTRAINT ck_task_cp_mark CHECK (mark IN
                            ('first-pass-complete', 'retro-done', 'review-wave-N',
                             'stabilized', 'merged', 'derived-to-child')),
    wave_seq              INTEGER,
    created_at            TEXT NOT NULL,
    base_commit_hash      TEXT NOT NULL,
    tasks_total           INTEGER NOT NULL,
    commits_total         INTEGER NOT NULL,
    fixes_total           INTEGER NOT NULL,
    evidence_debts_total  INTEGER NOT NULL
)",
    "CREATE UNIQUE INDEX uq_task_cp_milestone ON task_checkpoints(project_key, slug, mark, wave_seq)
  WHERE mark IN ('first-pass-complete', 'retro-done', 'review-wave-N', 'stabilized', 'merged')",
    "CREATE INDEX idx_task_cp_container ON task_checkpoints(project_key, slug, created_at)",
    "CREATE TRIGGER trg_task_checkpoints_no_update BEFORE UPDATE ON task_checkpoints
BEGIN SELECT RAISE(ABORT, 'task_checkpoints: append-only violation (update)'); END",
    "CREATE TRIGGER trg_task_checkpoints_no_delete BEFORE DELETE ON task_checkpoints
BEGIN SELECT RAISE(ABORT, 'task_checkpoints: append-only violation (delete)'); END",
    "CREATE TABLE task_edges (
    task_id          TEXT NOT NULL REFERENCES task_tasks(id),
    prerequisite_id  TEXT NOT NULL REFERENCES task_tasks(id),
    origin           TEXT NOT NULL
                     CONSTRAINT ck_task_edges_origin CHECK (origin IN ('manual', 'fix-chain', 'autoconfig')),
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    PRIMARY KEY (task_id, prerequisite_id)
)",
    "CREATE INDEX idx_task_edges_prerequisite ON task_edges(prerequisite_id)",
    "CREATE TABLE task_session_links (
    id          TEXT PRIMARY KEY,                      -- 纯 UUID（定位键）
    task_id     TEXT NOT NULL REFERENCES task_tasks(id),
    session_id  TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CONSTRAINT uq_task_tsl_task_session UNIQUE (task_id, session_id)
)",
    "CREATE INDEX idx_task_tsl_session ON task_session_links(session_id)",
    "CREATE TABLE task_records (
    id                 TEXT PRIMARY KEY,               -- 纯 UUID（定位键）
    task_id            TEXT NOT NULL REFERENCES task_tasks(id),
    verb               TEXT NOT NULL,
    from_status        TEXT,
    to_status          TEXT,
    note               TEXT,                           -- 非 submit 动词语境载荷（reason+summary 归一）
    payload_json       TEXT,                           -- 非 submit 动词的结构化载荷位
    dispatch_digest    TEXT,
    loop_sourced       INTEGER NOT NULL DEFAULT 0
                       CONSTRAINT ck_task_records_loop CHECK (loop_sourced IN (0, 1)),
    actor              TEXT NOT NULL
                       CONSTRAINT ck_task_records_actor CHECK (actor IN ('plugin-tool', 'ui', 'core')),
    session_id         TEXT,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
)",
    "CREATE INDEX idx_task_records_task    ON task_records(task_id, created_at)",
    "CREATE INDEX idx_task_records_session ON task_records(session_id)",
    "CREATE TRIGGER trg_task_records_no_update BEFORE UPDATE ON task_records
BEGIN SELECT RAISE(ABORT, 'task_records: append-only violation (update)'); END",
    "CREATE TRIGGER trg_task_records_no_delete BEFORE DELETE ON task_records
BEGIN SELECT RAISE(ABORT, 'task_records: append-only violation (delete)'); END",
];

const V2_STATEMENTS: [&str; 55] = [
    "CREATE TABLE task_settlements_v1_tmp (
    id            TEXT PRIMARY KEY,
    task_id       TEXT NOT NULL,
    seq           INTEGER NOT NULL,
    fix_root_id   TEXT,
    result        TEXT NOT NULL,
    ac_results_json TEXT NOT NULL DEFAULT '[]',
    commit_hash   TEXT,
    evidence_json TEXT,
    created_at    TEXT NOT NULL
)",
    "INSERT INTO task_settlements_v1_tmp (id, task_id, seq, fix_root_id, result, ac_results_json, commit_hash, evidence_json, created_at)
SELECT id, task_id, seq, fix_root_id, result, ac_results_json, commit_hash, evidence_json, created_at FROM task_settlements",
    "CREATE TABLE task_edges_v1_tmp (
    task_id          TEXT NOT NULL,
    prerequisite_id  TEXT NOT NULL,
    origin           TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    PRIMARY KEY (task_id, prerequisite_id)
)",
    "INSERT INTO task_edges_v1_tmp (task_id, prerequisite_id, origin, created_at, updated_at)
SELECT task_id, prerequisite_id, origin, created_at, updated_at FROM task_edges",
    "CREATE TABLE task_session_links_v1_tmp (
    id          TEXT PRIMARY KEY,
    task_id     TEXT NOT NULL,
    session_id  TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO task_session_links_v1_tmp (id, task_id, session_id, created_at, updated_at)
SELECT id, task_id, session_id, created_at, updated_at FROM task_session_links",
    "CREATE TABLE task_records_v1_tmp (
    id                 TEXT PRIMARY KEY,
    task_id            TEXT NOT NULL,
    verb               TEXT NOT NULL,
    from_status        TEXT,
    to_status          TEXT,
    note               TEXT,
    payload_json       TEXT,
    dispatch_digest    TEXT,
    loop_sourced       INTEGER NOT NULL DEFAULT 0,
    actor              TEXT NOT NULL,
    session_id         TEXT,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
)",
    "INSERT INTO task_records_v1_tmp (id, task_id, verb, from_status, to_status, note, payload_json, dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at)
SELECT id, task_id, verb, from_status, to_status, note, payload_json, dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at FROM task_records",
    "CREATE TABLE task_tasks_fix_v1_tmp (
    id              TEXT PRIMARY KEY,
    fix_of_task_id  TEXT NOT NULL
)",
    "INSERT INTO task_tasks_fix_v1_tmp (id, fix_of_task_id)
SELECT id, fix_of_task_id FROM task_tasks WHERE fix_of_task_id IS NOT NULL",
    "CREATE TABLE task_tasks_new (
    id              TEXT PRIMARY KEY,                      -- 纯 UUID（写入点 addTask 生成；业务唯一由 uq_task_tasks_project_slug_local 承担）
    slug            TEXT NOT NULL,                         -- 容器键（通用执行容器，无容器主表）
    local_id        TEXT NOT NULL,
    title           TEXT NOT NULL,
    task_type       TEXT NOT NULL,
    task_status     TEXT NOT NULL DEFAULT 'pending'
                    CONSTRAINT ck_task_tasks_status CHECK (task_status IN
                      ('pending', 'in_progress', 'completed', 'blocked',
                       'suspended', 'interrupted', 'skipped', 'rejected')),
    brief           TEXT,                                  -- 任务简报正文内容源（worker 简报 TITLE 后裸文本段）
    ac_json         TEXT,                                  -- AC 承担面（任务定义侧清单）——task 唯一验收承接面
    priority        TEXT CONSTRAINT ck_task_tasks_priority CHECK (priority IN ('P0', 'P1', 'P2')),
    scope_json      TEXT,                                  -- 受影响文件范围（结构化对象 JSON）
    context_json    TEXT,                                  -- 附加上下文注入（KEY=VALUE JSON）
    facets          TEXT,                                  -- 强制域声明（JSON 字符串数组可空——NULL = 未声明存量卡）
    fix_of_task_id  TEXT REFERENCES task_tasks(id),        -- fix 链前驱（域内 FK 可空）——fix 判别单源
    complexity      TEXT NOT NULL DEFAULT 'medium'
                    CONSTRAINT ck_task_tasks_complexity CHECK (complexity IN ('low', 'medium', 'high')),
    project_key       TEXT NOT NULL,                       -- 行级归属键（cwd 纯函数派生，无 default）
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    CONSTRAINT uq_task_tasks_project_slug_local UNIQUE (project_key, slug, local_id)
)",
    "INSERT INTO task_tasks_new (id, slug, local_id, title, task_type, task_status, brief, ac_json, priority, scope_json, context_json, facets, fix_of_task_id, complexity, project_key, created_at, updated_at)
SELECT id, slug, local_id, title, task_type, task_status, brief, ac_json, priority, scope_json, context_json, NULL, NULL, complexity, project_key, created_at, updated_at FROM task_tasks",
    "INSERT INTO task_tasks_new (id, slug, local_id, title, task_type, priority, project_key, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '', '', '',
  CASE WHEN (SELECT COUNT(*) FROM task_tasks) = (SELECT COUNT(*) FROM task_tasks_new)
       THEN 'coding-feature' ELSE 'guard-abort' END,
  CASE WHEN (SELECT COUNT(*) FROM task_tasks) = (SELECT COUNT(*) FROM task_tasks_new)
       THEN 'P0' ELSE 'guard-abort' END,
  '', '', ''",
    "DELETE FROM task_tasks_new WHERE id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_records",
    "DROP TABLE task_session_links",
    "DROP TABLE task_edges",
    "DROP TABLE task_settlements",
    "DROP TABLE task_tasks",
    "ALTER TABLE task_tasks_new RENAME TO task_tasks",
    "CREATE INDEX idx_task_tasks_container ON task_tasks(project_key, slug, task_status)",
    "CREATE INDEX idx_task_tasks_fix       ON task_tasks(fix_of_task_id)",
    "UPDATE task_tasks SET fix_of_task_id = (SELECT f.fix_of_task_id FROM task_tasks_fix_v1_tmp f WHERE f.id = task_tasks.id)
WHERE id IN (SELECT id FROM task_tasks_fix_v1_tmp)",
    "INSERT INTO task_tasks (id, slug, local_id, title, task_type, priority, project_key, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '', '', '',
  CASE WHEN (SELECT COUNT(*) FROM task_tasks_fix_v1_tmp) = (SELECT COUNT(*) FROM task_tasks WHERE fix_of_task_id IS NOT NULL)
       THEN 'coding-feature' ELSE 'guard-abort' END,
  CASE WHEN (SELECT COUNT(*) FROM task_tasks_fix_v1_tmp) = (SELECT COUNT(*) FROM task_tasks WHERE fix_of_task_id IS NOT NULL)
       THEN 'P0' ELSE 'guard-abort' END,
  '', '', ''",
    "DELETE FROM task_tasks WHERE id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_tasks_fix_v1_tmp",
    "CREATE TABLE task_settlements (
    id            TEXT PRIMARY KEY,                        -- 定位键（纯 UUID）——全局单调性由 (created_at, seq) 承担，id 仅 tiebreaker
    task_id       TEXT NOT NULL REFERENCES task_tasks(id), -- 任务定位；归属/容器维度经 JOIN tasks 传导
    seq           INTEGER NOT NULL,                        -- 同 task_id 链内单调递增
    fix_root_id   TEXT,                                    -- fix 链身份列：链首结算行 id（可空 = 非 fix 链）
    result        TEXT NOT NULL CONSTRAINT ck_task_settle_result
                    CHECK (result IN ('success', 'blocked')),
    ac_results_json TEXT NOT NULL DEFAULT '[]',            -- AC 核销快照（[{criterion, met, evidence?}] 单列同位）
    commit_hash   TEXT,                                    -- fix density 口径消费列
    evidence_json TEXT,                                    -- submit 全语义载荷终态聚合（success/blocked 两形同构）
    created_at    TEXT NOT NULL                            -- 原结算时戳
)",
    "CREATE UNIQUE INDEX uq_task_settle_seq ON task_settlements(task_id, seq)",
    "INSERT INTO task_settlements (id, task_id, seq, fix_root_id, result, ac_results_json, commit_hash, evidence_json, created_at)
SELECT id, task_id, seq, fix_root_id, result, ac_results_json, commit_hash, evidence_json, created_at FROM task_settlements_v1_tmp",
    "INSERT INTO task_settlements (id, task_id, seq, result, ac_results_json, created_at)
SELECT 'task-loop-migration-conservation-guard', '', 0,
  CASE WHEN (SELECT COUNT(*) FROM task_settlements_v1_tmp) = (SELECT COUNT(*) FROM task_settlements)
       THEN 'success' ELSE 'guard-abort' END,
  '[]', ''",
    "DELETE FROM task_settlements WHERE id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_settlements_v1_tmp",
    "CREATE TABLE task_edges (
    task_id          TEXT NOT NULL REFERENCES task_tasks(id),
    prerequisite_id  TEXT NOT NULL REFERENCES task_tasks(id),
    origin           TEXT NOT NULL
                     CONSTRAINT ck_task_edges_origin CHECK (origin IN ('manual', 'fix-chain', 'autoconfig')),
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    PRIMARY KEY (task_id, prerequisite_id)
)",
    "CREATE INDEX idx_task_edges_prerequisite ON task_edges(prerequisite_id)",
    "INSERT INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
SELECT task_id, prerequisite_id, origin, created_at, updated_at FROM task_edges_v1_tmp",
    "INSERT INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '',
  CASE WHEN (SELECT COUNT(*) FROM task_edges_v1_tmp) = (SELECT COUNT(*) FROM task_edges)
       THEN 'manual' ELSE 'guard-abort' END,
  '', ''",
    "DELETE FROM task_edges WHERE task_id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_edges_v1_tmp",
    "CREATE TABLE task_session_links (
    id          TEXT PRIMARY KEY,                      -- 纯 UUID（定位键）
    task_id     TEXT NOT NULL REFERENCES task_tasks(id),
    session_id  TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CONSTRAINT uq_task_tsl_task_session UNIQUE (task_id, session_id)
)",
    "CREATE INDEX idx_task_tsl_session ON task_session_links(session_id)",
    "INSERT INTO task_session_links (id, task_id, session_id, created_at, updated_at)
SELECT id, task_id, session_id, created_at, updated_at FROM task_session_links_v1_tmp",
    "INSERT INTO task_session_links (id, task_id, session_id, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '', '',
  CASE WHEN (SELECT COUNT(*) FROM task_session_links_v1_tmp) = (SELECT COUNT(*) FROM task_session_links)
       THEN '' ELSE NULL END,
  ''",
    "DELETE FROM task_session_links WHERE id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_session_links_v1_tmp",
    "CREATE TABLE task_records (
    id                 TEXT PRIMARY KEY,               -- 纯 UUID（定位键）
    task_id            TEXT NOT NULL REFERENCES task_tasks(id),
    verb               TEXT NOT NULL,
    from_status        TEXT,
    to_status          TEXT,
    note               TEXT,                           -- 非 submit 动词语境载荷（reason+summary 归一）
    payload_json       TEXT,                           -- 非 submit 动词的结构化载荷位
    dispatch_digest    TEXT,
    loop_sourced       INTEGER NOT NULL DEFAULT 0
                       CONSTRAINT ck_task_records_loop CHECK (loop_sourced IN (0, 1)),
    actor              TEXT NOT NULL
                       CONSTRAINT ck_task_records_actor CHECK (actor IN ('plugin-tool', 'ui', 'core')),
    session_id         TEXT,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
)",
    "CREATE INDEX idx_task_records_task    ON task_records(task_id, created_at)",
    "CREATE INDEX idx_task_records_session ON task_records(session_id)",
    "INSERT INTO task_records (id, task_id, verb, from_status, to_status, note, payload_json, dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at)
SELECT id, task_id, verb, from_status, to_status, note, payload_json, dispatch_digest, loop_sourced, actor, session_id, created_at, updated_at FROM task_records_v1_tmp",
    "INSERT INTO task_records (id, task_id, verb, loop_sourced, actor, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '', 'add',
  CASE WHEN (SELECT COUNT(*) FROM task_records_v1_tmp) = (SELECT COUNT(*) FROM task_records)
       THEN 0 ELSE 2 END,
  'core', '', ''",
    "DELETE FROM task_records WHERE id = 'task-loop-migration-conservation-guard'",
    "DROP TABLE task_records_v1_tmp",
    "CREATE TRIGGER trg_task_settlements_no_update BEFORE UPDATE ON task_settlements
BEGIN SELECT RAISE(ABORT, 'task_settlements: append-only violation (update)'); END",
    "CREATE TRIGGER trg_task_settlements_no_delete BEFORE DELETE ON task_settlements
BEGIN SELECT RAISE(ABORT, 'task_settlements: append-only violation (delete)'); END",
    "CREATE TRIGGER trg_task_records_no_update BEFORE UPDATE ON task_records
BEGIN SELECT RAISE(ABORT, 'task_records: append-only violation (update)'); END",
    "CREATE TRIGGER trg_task_records_no_delete BEFORE DELETE ON task_records
BEGIN SELECT RAISE(ABORT, 'task_records: append-only violation (delete)'); END",
];

const V3_STATEMENTS: [&str; 1] = ["ALTER TABLE task_tasks ADD COLUMN expert TEXT"];

const V4_STATEMENTS: [&str; 5] = [
    "ALTER TABLE task_tasks RENAME COLUMN facets TO tiers",
    "UPDATE task_tasks SET tiers = NULL
WHERE tiers IS NOT NULL AND (json_valid(tiers) = 0 OR json_type(tiers) != 'array')",
    "UPDATE task_tasks SET tiers = (
  SELECT CASE WHEN COUNT(*) = 0 THEN NULL ELSE json_group_array(m.tier) END
  FROM (
    SELECT CASE e.value
      WHEN 'ui' THEN 'ui'
      WHEN 'desktop' THEN 'ui'
      WHEN 'mobile-app' THEN 'ui'
      WHEN 'tui' THEN 'ui'
      WHEN 'browser-extension' THEN 'ui'
      WHEN 'web-server' THEN 'public-api'
      WHEN 'cli' THEN 'public-api'
      WHEN 'api' THEN 'internal-api'
      WHEN 'mq' THEN 'internal-api'
      WHEN 'cron' THEN 'internal-api'
      WHEN 'db-migration' THEN 'internal-api'
      WHEN 'library' THEN 'function'
      WHEN 'sdk' THEN 'function'
      WHEN 'pure-logic' THEN 'function'
      WHEN 'docs' THEN 'docs'
      WHEN 'public-api' THEN 'public-api'
      WHEN 'internal-api' THEN 'internal-api'
      WHEN 'function' THEN 'function'
      WHEN 'chore' THEN 'chore'
      ELSE NULL END AS tier, CAST(e.key AS INTEGER) AS ord
    FROM json_each(task_tasks.tiers) AS e
  ) AS m
  WHERE m.tier IS NOT NULL
    AND NOT EXISTS (
      SELECT 1
      FROM (
        SELECT CASE e2.value
      WHEN 'ui' THEN 'ui'
      WHEN 'desktop' THEN 'ui'
      WHEN 'mobile-app' THEN 'ui'
      WHEN 'tui' THEN 'ui'
      WHEN 'browser-extension' THEN 'ui'
      WHEN 'web-server' THEN 'public-api'
      WHEN 'cli' THEN 'public-api'
      WHEN 'api' THEN 'internal-api'
      WHEN 'mq' THEN 'internal-api'
      WHEN 'cron' THEN 'internal-api'
      WHEN 'db-migration' THEN 'internal-api'
      WHEN 'library' THEN 'function'
      WHEN 'sdk' THEN 'function'
      WHEN 'pure-logic' THEN 'function'
      WHEN 'docs' THEN 'docs'
      WHEN 'public-api' THEN 'public-api'
      WHEN 'internal-api' THEN 'internal-api'
      WHEN 'function' THEN 'function'
      WHEN 'chore' THEN 'chore'
      ELSE NULL END AS tier2, CAST(e2.key AS INTEGER) AS ord2
        FROM json_each(task_tasks.tiers) AS e2
      ) AS d
      WHERE d.ord2 < m.ord AND d.tier2 = m.tier
    )
  ORDER BY m.ord
)
WHERE tiers IS NOT NULL",
    "INSERT INTO task_tasks (id, slug, local_id, title, task_type, priority, project_key, created_at, updated_at)
SELECT 'task-loop-migration-conservation-guard', '', '', '',
  CASE WHEN NOT EXISTS (
    SELECT 1
    FROM (SELECT tiers FROM task_tasks WHERE tiers IS NOT NULL) t, json_each(t.tiers) j
    WHERE j.value NOT IN ('ui', 'public-api', 'internal-api', 'function', 'chore', 'docs')
  ) THEN 'coding-feature' ELSE 'guard-abort' END,
  CASE WHEN NOT EXISTS (
    SELECT 1
    FROM (SELECT tiers FROM task_tasks WHERE tiers IS NOT NULL) t, json_each(t.tiers) j
    WHERE j.value NOT IN ('ui', 'public-api', 'internal-api', 'function', 'chore', 'docs')
  ) THEN 'P0' ELSE 'guard-abort' END,
  '', '', ''",
    "DELETE FROM task_tasks WHERE id = 'task-loop-migration-conservation-guard'",
];

/// task 域开库入口：机制与拒绝语义由 forge-db 的开库代码承担，
/// 两种拒开收敛为本域 typed 错误码（指纹不符、版本超限），均零写入。
pub fn open_task_db(file: &Path, backup_date: &str) -> Result<rusqlite::Connection, TaskError> {
    forge_db::open_database(file, TASK_DOMAIN, &task_migrations(), backup_date).map_err(|e| {
        use forge_db::OpenError;
        match e {
            OpenError::DigestMismatch { version, .. } => {
                TaskError::MigrationDigestMismatch { version }
            }
            OpenError::VersionAhead { found, max } => TaskError::SchemaVersionAhead { found, max },
            other => TaskError::DbOpen(other.to_string()),
        }
    })
}

/// task 域 v1→v4 迁移序列，按版本号升序。
#[must_use]
pub fn task_migrations() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            statements: V1_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
        Migration {
            version: 2,
            statements: V2_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
        Migration {
            version: 3,
            statements: V3_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
        Migration {
            version: 4,
            statements: V4_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
    ]
}
