//! spec 域迁移语句正本与域锚。
//!
//! v1→v3 语句文本原样取自参照 `plugins/spec/host/db/migrations/version-{1,2,3}.ts`
//! （dsh-forge@91a4736d），逐字节一致——指纹 = SHA-256(JSON.stringify(语句数组))，
//! 文本漂移即指纹漂移。PRAGMA 与机制表 `schema_meta`/`migration_digests` 由 forge-db
//! 的开库机制承担，不入迁移语句。

use forge_db::Migration;

/// 分域版本线锚：版本行与指纹行都落在 `(domain='spec', version)` 上。
pub const SPEC_DOMAIN: &str = "spec";

const V1_STATEMENTS: [&str; 11] = [
    "CREATE TABLE spec_specs (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID（写入点 createSpec 生成；业务唯一由 uq_spec_specs_project_slug 承担）
    slug         TEXT NOT NULL,                       -- Spec 文档目录键（.forge/specs/{slug}/）与对外逻辑键
    title        TEXT NOT NULL,
    spec_status   TEXT NOT NULL DEFAULT 'draft'
                  CONSTRAINT ck_spec_specs_status CHECK (spec_status IN
                    ('draft', 'under-review', 'accepted', 'archived')),
    tiers_json   TEXT NOT NULL DEFAULT '[]'
                  CONSTRAINT ck_spec_specs_tiers CHECK (json_valid(tiers_json)),
    project_key  TEXT NOT NULL,                       -- 行级归属键（cwd 纯函数派生，无 default）
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    CONSTRAINT uq_spec_specs_project_slug UNIQUE (project_key, slug)
)",
    "CREATE INDEX idx_spec_specs_listing ON spec_specs(project_key, spec_status, created_at)",
    "CREATE TABLE spec_goals (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    spec_id     TEXT NOT NULL REFERENCES spec_specs(id),
    sort_key    INTEGER NOT NULL,                     -- Goal 呈现序（goal 间无依赖拓扑，纯排序）
    title       TEXT NOT NULL,
    brief       TEXT,                                 -- Goal 简报（拆解上下文承载，可空）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "CREATE UNIQUE INDEX uq_spec_goals_order ON spec_goals(spec_id, sort_key)",
    "CREATE TABLE spec_acs (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    goal_id     TEXT NOT NULL REFERENCES spec_goals(id),
    sort_key    INTEGER NOT NULL,                     -- AC 呈现序
    criterion   TEXT NOT NULL,                        -- 判据原文（逐字精确——对齐键本体）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "CREATE UNIQUE INDEX uq_spec_acs_order ON spec_acs(goal_id, sort_key)",
    "CREATE TABLE spec_docs (
    spec_id     TEXT PRIMARY KEY REFERENCES spec_specs(id),   -- 1:1：登记行以 spec_id 为自然键 PK
    rel_path    TEXT NOT NULL,                          -- 相对项目根路径（createSpec 随参显式）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "CREATE TABLE spec_transitions (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    spec_id     TEXT NOT NULL REFERENCES spec_specs(id),
    from_status TEXT NOT NULL
                CONSTRAINT ck_spec_trans_from CHECK (from_status IN
                  ('draft', 'under-review', 'accepted', 'archived')),
    to_status   TEXT NOT NULL
                CONSTRAINT ck_spec_trans_to CHECK (to_status IN
                  ('draft', 'under-review', 'accepted', 'archived')),
    note        TEXT,                                 -- 驳回理由留痕（驳回行服务层强制非空）
    actor       TEXT NOT NULL
                CONSTRAINT ck_spec_trans_actor CHECK (actor IN ('plugin-tool', 'ui')),
    created_at  TEXT NOT NULL
)",
    "CREATE INDEX idx_spec_transitions_spec ON spec_transitions(spec_id, created_at)",
    "CREATE TRIGGER trg_spec_transitions_no_update BEFORE UPDATE ON spec_transitions
BEGIN SELECT RAISE(ABORT, 'spec_transitions: append-only violation (update)'); END",
    "CREATE TRIGGER trg_spec_transitions_no_delete BEFORE DELETE ON spec_transitions
BEGIN SELECT RAISE(ABORT, 'spec_transitions: append-only violation (delete)'); END",
];

const V2_STATEMENTS: [&str; 48] = [
    "CREATE TABLE spec_roadmaps (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID
    project_key  TEXT NOT NULL,                       -- 行级归属键（容器表唯一落点）
    slug         TEXT NOT NULL,                       -- 对外逻辑键（queryRoadmap 定位主径）
    title        TEXT NOT NULL,
    brief        TEXT,                                -- 目标简报（可空——title 一句话足够时省略）
    ac_json      TEXT NOT NULL DEFAULT '[]'
                 CONSTRAINT ck_spec_roadmaps_ac CHECK (json_valid(ac_json)),
    roadmap_status TEXT NOT NULL DEFAULT 'pending'
                 CONSTRAINT ck_spec_roadmaps_status CHECK (roadmap_status IN
                   ('pending', 'in_progress', 'awaiting_acceptance', 'completed')),
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    CONSTRAINT uq_spec_roadmaps_project_slug UNIQUE (project_key, slug)
)",
    "CREATE INDEX idx_spec_roadmaps_listing ON spec_roadmaps(project_key, created_at)",
    "CREATE TABLE spec_milestones (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    roadmap_id  TEXT NOT NULL,                        -- 承载归属：必属某 roadmap（逻辑关联→spec_roadmaps.id·零 FK·服务层守卫）
    seq         INTEGER NOT NULL,                     -- 推进序（同 roadmap 下按序突击）
    title       TEXT NOT NULL,
    brief       TEXT,                                 -- 目标简报（可空——承载的 roadmap AC 分解思路/边界）
    ac_json     TEXT NOT NULL DEFAULT '[]'
                CONSTRAINT ck_spec_milestones_ac CHECK (json_valid(ac_json)),
    milestone_status TEXT NOT NULL DEFAULT 'pending'
                CONSTRAINT ck_spec_milestones_status CHECK (milestone_status IN
                  ('pending', 'in_progress', 'awaiting_acceptance', 'completed')),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    CONSTRAINT uq_spec_milestones_order UNIQUE (roadmap_id, seq)
)",
    "CREATE TABLE spec_goals_v1_tmp (
    id          TEXT PRIMARY KEY,
    spec_id     TEXT NOT NULL,
    sort_key    INTEGER NOT NULL,
    title       TEXT NOT NULL,
    brief       TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_goals_v1_tmp (id, spec_id, sort_key, title, brief, created_at, updated_at)
SELECT id, spec_id, sort_key, title, brief, created_at, updated_at FROM spec_goals",
    "CREATE TABLE spec_acs_v1_tmp (
    id          TEXT PRIMARY KEY,
    goal_id     TEXT NOT NULL,
    sort_key    INTEGER NOT NULL,
    criterion   TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_acs_v1_tmp (id, goal_id, sort_key, criterion, created_at, updated_at)
SELECT id, goal_id, sort_key, criterion, created_at, updated_at FROM spec_acs",
    "CREATE TABLE spec_docs_v1_tmp (
    spec_id     TEXT PRIMARY KEY,
    rel_path    TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_docs_v1_tmp (spec_id, rel_path, created_at, updated_at)
SELECT spec_id, rel_path, created_at, updated_at FROM spec_docs",
    "CREATE TABLE spec_transitions_v1_tmp (
    id          TEXT PRIMARY KEY,
    spec_id     TEXT NOT NULL,
    from_status TEXT NOT NULL,
    to_status   TEXT NOT NULL,
    note        TEXT,
    actor       TEXT NOT NULL,
    created_at  TEXT NOT NULL
)",
    "INSERT INTO spec_transitions_v1_tmp (id, spec_id, from_status, to_status, note, actor, created_at)
SELECT id, spec_id, from_status, to_status, note, actor, created_at FROM spec_transitions",
    "CREATE TABLE spec_specs_new (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID（写入点 createSpec 生成；业务唯一由 uq_spec_specs_project_slug 承担）
    slug         TEXT NOT NULL,                       -- Spec 文档目录键（.forge/specs/{slug}/）与对外逻辑键
    title        TEXT NOT NULL,
    spec_status   TEXT NOT NULL DEFAULT 'draft'
                  CONSTRAINT ck_spec_specs_status CHECK (spec_status IN
                    ('draft', 'awaiting_approval', 'approved', 'in_progress',
                     'awaiting_acceptance', 'completed')),
    tiers_json   TEXT NOT NULL DEFAULT '[]'
                 CONSTRAINT ck_spec_specs_tiers CHECK (json_valid(tiers_json)),
    project_key  TEXT NOT NULL,                       -- 行级归属键（cwd 纯函数派生，无 default）
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    milestone_id  TEXT,                                -- 可空 = 未挂链缺席态（逻辑关联→spec_milestones.id·零 FK·服务层守卫）
    CONSTRAINT uq_spec_specs_project_slug UNIQUE (project_key, slug)
)",
    "INSERT INTO spec_specs_new (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at, milestone_id)
SELECT id, slug, title,
  CASE spec_status
    WHEN 'under-review' THEN 'awaiting_approval'
    WHEN 'accepted'     THEN 'approved'
    WHEN 'archived'     THEN 'completed'
    ELSE spec_status
  END,
  tiers_json, project_key, created_at, updated_at, NULL
FROM spec_specs",
    "INSERT INTO spec_specs_new (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at)
SELECT 'spec-migration-conservation-guard', '', '',
  CASE WHEN (SELECT COUNT(*) FROM spec_specs) = (SELECT COUNT(*) FROM spec_specs_new)
       THEN 'draft' ELSE 'guard-abort' END,
  '[]', '', '', ''",
    "DELETE FROM spec_specs_new WHERE id = 'spec-migration-conservation-guard'",
    "DROP TABLE spec_docs",
    "DROP TABLE spec_acs",
    "DROP TABLE spec_goals",
    "DROP TABLE spec_transitions",
    "DROP TABLE spec_specs",
    "ALTER TABLE spec_specs_new RENAME TO spec_specs",
    "CREATE INDEX idx_spec_specs_listing ON spec_specs(project_key, spec_status, created_at)",
    "CREATE TABLE spec_goals (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    spec_id     TEXT NOT NULL REFERENCES spec_specs(id),
    sort_key    INTEGER NOT NULL,                     -- Goal 呈现序（goal 间无依赖拓扑，纯排序）
    title       TEXT NOT NULL,
    brief       TEXT,                                 -- Goal 简报（拆解上下文承载，可空）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "CREATE UNIQUE INDEX uq_spec_goals_order ON spec_goals(spec_id, sort_key)",
    "INSERT INTO spec_goals (id, spec_id, sort_key, title, brief, created_at, updated_at)
SELECT id, spec_id, sort_key, title, brief, created_at, updated_at FROM spec_goals_v1_tmp",
    "DROP TABLE spec_goals_v1_tmp",
    "CREATE TABLE spec_acs (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    goal_id     TEXT NOT NULL REFERENCES spec_goals(id),
    sort_key    INTEGER NOT NULL,                     -- AC 呈现序
    criterion   TEXT NOT NULL,                        -- 判据原文（逐字精确——对齐键本体）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "CREATE UNIQUE INDEX uq_spec_acs_order ON spec_acs(goal_id, sort_key)",
    "INSERT INTO spec_acs (id, goal_id, sort_key, criterion, created_at, updated_at)
SELECT id, goal_id, sort_key, criterion, created_at, updated_at FROM spec_acs_v1_tmp",
    "DROP TABLE spec_acs_v1_tmp",
    "CREATE TABLE spec_docs (
    spec_id     TEXT PRIMARY KEY REFERENCES spec_specs(id),   -- 1:1：登记行以 spec_id 为自然键 PK
    rel_path    TEXT NOT NULL,                          -- 相对项目根路径（createSpec 随参显式）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_docs (spec_id, rel_path, created_at, updated_at)
SELECT spec_id, rel_path, created_at, updated_at FROM spec_docs_v1_tmp",
    "DROP TABLE spec_docs_v1_tmp",
    "CREATE INDEX idx_spec_specs_milestone ON spec_specs(milestone_id, spec_status) WHERE milestone_id IS NOT NULL",
    "CREATE TABLE spec_transitions_new (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID
    entity_kind  TEXT NOT NULL
                 CONSTRAINT ck_spec_trans_kind CHECK (entity_kind IN
                   ('spec', 'goal', 'milestone', 'roadmap')),
    entity_id    TEXT NOT NULL,                       -- 逻辑关联→各实体表 id（零 FK·服务层守卫）
    from_status  TEXT NOT NULL,                       -- 流转源态（值域 per-kind 应用层校验——DDL 零枚举）
    to_status    TEXT NOT NULL,                       -- 流转目标态（值域校验同上）
    note         TEXT,                                -- 驳回/退回理由留痕（驳回/退回行服务层强制非空）
    actor        TEXT NOT NULL
                 CONSTRAINT ck_spec_trans_actor CHECK (actor IN ('plugin-tool', 'ui')),
    created_at   TEXT NOT NULL
)",
    "INSERT INTO spec_transitions_new (id, entity_kind, entity_id, from_status, to_status, note, actor, created_at)
SELECT id, 'spec', spec_id, from_status, to_status, note, actor, created_at
FROM spec_transitions_v1_tmp",
    "INSERT INTO spec_transitions_new (id, entity_kind, entity_id, from_status, to_status, actor, created_at)
SELECT 'spec-migration-conservation-guard',
  CASE WHEN (SELECT COUNT(*) FROM spec_transitions_v1_tmp) = (SELECT COUNT(*) FROM spec_transitions_new)
       THEN 'spec' ELSE 'guard-abort' END,
  '', 'draft', 'draft', 'plugin-tool', ''",
    "DELETE FROM spec_transitions_new WHERE id = 'spec-migration-conservation-guard'",
    "DROP TABLE spec_transitions_v1_tmp",
    "ALTER TABLE spec_transitions_new RENAME TO spec_transitions",
    "CREATE INDEX idx_spec_trans_entity ON spec_transitions(entity_kind, entity_id, created_at)",
    "CREATE TRIGGER trg_spec_trans_no_update BEFORE UPDATE ON spec_transitions
BEGIN SELECT RAISE(ABORT, 'spec_transitions: append-only violation (update)'); END",
    "CREATE TRIGGER trg_spec_trans_no_delete BEFORE DELETE ON spec_transitions
BEGIN SELECT RAISE(ABORT, 'spec_transitions: append-only violation (delete)'); END",
    "ALTER TABLE spec_goals ADD COLUMN goal_status  TEXT NOT NULL DEFAULT 'pending'
               CONSTRAINT ck_spec_goals_status CHECK (goal_status IN
                 ('pending', 'in_progress', 'auto_reviewing', 'awaiting_confirmation', 'completed'))",
    "CREATE TABLE spec_reviews (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID
    entity_kind  TEXT NOT NULL
                 CONSTRAINT ck_spec_reviews_kind CHECK (entity_kind IN
                   ('spec', 'goal', 'milestone', 'roadmap')),
    entity_id    TEXT NOT NULL,                       -- 逻辑关联→各实体表 id（零 FK·服务层守卫）
    verdict      TEXT NOT NULL
                 CONSTRAINT ck_spec_reviews_verdict CHECK (verdict IN ('passed', 'failed')),
    content      TEXT NOT NULL,                       -- 报告正文（逐条对照输出 / 验收对照摘要）
    gap_note     TEXT,                                -- 缺口注记（failed 服务层强制非空——退回定位）
    actor        TEXT NOT NULL
                 CONSTRAINT ck_spec_reviews_actor CHECK (actor IN ('plugin-tool', 'ui')),
    created_at   TEXT NOT NULL
)",
    "CREATE INDEX idx_spec_reviews_entity ON spec_reviews(entity_kind, entity_id, created_at)",
    "CREATE TRIGGER trg_spec_reviews_no_update BEFORE UPDATE ON spec_reviews
BEGIN SELECT RAISE(ABORT, 'spec_reviews: append-only violation (update)'); END",
    "CREATE TRIGGER trg_spec_reviews_no_delete BEFORE DELETE ON spec_reviews
BEGIN SELECT RAISE(ABORT, 'spec_reviews: append-only violation (delete)'); END",
];

const V3_STATEMENTS: [&str; 28] = [
    "CREATE TABLE spec_goals_v2_tmp (
    id          TEXT PRIMARY KEY,
    spec_id     TEXT NOT NULL,
    sort_key    INTEGER NOT NULL,
    title       TEXT NOT NULL,
    brief       TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    goal_status TEXT NOT NULL
)",
    "INSERT INTO spec_goals_v2_tmp (id, spec_id, sort_key, title, brief, created_at, updated_at, goal_status)
SELECT id, spec_id, sort_key, title, brief, created_at, updated_at, goal_status FROM spec_goals",
    "CREATE TABLE spec_acs_v2_tmp (
    id          TEXT PRIMARY KEY,
    goal_id     TEXT NOT NULL,
    sort_key    INTEGER NOT NULL,
    criterion   TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_acs_v2_tmp (id, goal_id, sort_key, criterion, created_at, updated_at)
SELECT id, goal_id, sort_key, criterion, created_at, updated_at FROM spec_acs",
    "CREATE TABLE spec_docs_v2_tmp (
    spec_id     TEXT PRIMARY KEY,
    rel_path    TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_docs_v2_tmp (spec_id, rel_path, created_at, updated_at)
SELECT spec_id, rel_path, created_at, updated_at FROM spec_docs",
    "CREATE TABLE spec_specs_new (
    id           TEXT PRIMARY KEY,                    -- 纯 UUID（写入点 createSpec 生成；业务唯一由 uq_spec_specs_project_slug 承担）
    slug         TEXT NOT NULL,                       -- Spec 文档目录键（.forge/specs/{slug}/）与对外逻辑键
    title        TEXT NOT NULL,
    spec_status   TEXT NOT NULL DEFAULT 'draft'
                  CONSTRAINT ck_spec_specs_status CHECK (spec_status IN
                    ('draft', 'awaiting_approval', 'approved', 'in_progress',
                     'awaiting_acceptance', 'completed', 'discarded')),
    tiers_json   TEXT NOT NULL DEFAULT '[]'
                 CONSTRAINT ck_spec_specs_tiers CHECK (json_valid(tiers_json)),
    project_key  TEXT NOT NULL,                       -- 行级归属键（cwd 纯函数派生，无 default）
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL,
    milestone_id  TEXT,                                -- 可空 = 未挂链缺席态（逻辑关联→spec_milestones.id·零 FK·服务层守卫）
    CONSTRAINT uq_spec_specs_project_slug UNIQUE (project_key, slug)
)",
    "INSERT INTO spec_specs_new (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at, milestone_id)
SELECT id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at, milestone_id
FROM spec_specs",
    "INSERT INTO spec_specs_new (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at)
SELECT 'spec-migration-conservation-guard', '', '',
  CASE WHEN (SELECT COUNT(*) FROM spec_specs) = (SELECT COUNT(*) FROM spec_specs_new)
       THEN 'draft' ELSE 'guard-abort' END,
  '[]', '', '', ''",
    "DELETE FROM spec_specs_new WHERE id = 'spec-migration-conservation-guard'",
    "DROP TABLE spec_docs",
    "DROP TABLE spec_acs",
    "DROP TABLE spec_goals",
    "DROP TABLE spec_specs",
    "ALTER TABLE spec_specs_new RENAME TO spec_specs",
    "CREATE TABLE spec_goals (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    spec_id     TEXT NOT NULL REFERENCES spec_specs(id),
    sort_key    INTEGER NOT NULL,                     -- Goal 呈现序（goal 间无依赖拓扑，纯排序）
    title       TEXT NOT NULL,
    brief       TEXT,                                 -- Goal 简报（拆解上下文承载，可空）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    goal_status  TEXT NOT NULL DEFAULT 'pending'
                 CONSTRAINT ck_spec_goals_status CHECK (goal_status IN
                   ('pending', 'in_progress', 'auto_reviewing', 'awaiting_confirmation', 'completed'))
)",
    "INSERT INTO spec_goals (id, spec_id, sort_key, title, brief, created_at, updated_at, goal_status)
SELECT id, spec_id, sort_key, title, brief, created_at, updated_at, goal_status FROM spec_goals_v2_tmp",
    "DROP TABLE spec_goals_v2_tmp",
    "CREATE TABLE spec_acs (
    id          TEXT PRIMARY KEY,                     -- 纯 UUID
    goal_id     TEXT NOT NULL REFERENCES spec_goals(id),
    sort_key    INTEGER NOT NULL,                     -- AC 呈现序
    criterion   TEXT NOT NULL,                        -- 判据原文（逐字精确——对齐键本体）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_acs (id, goal_id, sort_key, criterion, created_at, updated_at)
SELECT id, goal_id, sort_key, criterion, created_at, updated_at FROM spec_acs_v2_tmp",
    "DROP TABLE spec_acs_v2_tmp",
    "CREATE TABLE spec_docs (
    spec_id     TEXT PRIMARY KEY REFERENCES spec_specs(id),   -- 1:1：登记行以 spec_id 为自然键 PK
    rel_path    TEXT NOT NULL,                          -- 相对项目根路径（createSpec 随参显式）
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
)",
    "INSERT INTO spec_docs (spec_id, rel_path, created_at, updated_at)
SELECT spec_id, rel_path, created_at, updated_at FROM spec_docs_v2_tmp",
    "DROP TABLE spec_docs_v2_tmp",
    "CREATE INDEX idx_spec_specs_listing ON spec_specs(project_key, spec_status, created_at)",
    "CREATE INDEX idx_spec_specs_milestone ON spec_specs(milestone_id, spec_status) WHERE milestone_id IS NOT NULL",
    "CREATE UNIQUE INDEX uq_spec_goals_order ON spec_goals(spec_id, sort_key)",
    "CREATE UNIQUE INDEX uq_spec_acs_order ON spec_acs(goal_id, sort_key)",
];

/// spec 域 v1→v3 迁移序列，按版本号升序。
#[must_use]
pub fn spec_migrations() -> Vec<Migration> {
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
    ]
}
