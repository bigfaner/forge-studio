use forge_db::Migration;

use crate::errors::ProjectError;

pub const PROJECT_DOMAIN: &str = "project";
pub const PROJECT_VERSION_CEILING: u32 = 2;

const V1_STATEMENTS: [&str; 6] = [
    "CREATE TABLE project_projects (
    id                   TEXT PRIMARY KEY,
    project_key          TEXT NOT NULL UNIQUE,
    title                TEXT NOT NULL,
    forge_dir            TEXT NOT NULL,
    forge_dir_external   INTEGER NOT NULL DEFAULT 0 CHECK (forge_dir_external IN (0, 1)),
    worktree_dir         TEXT NOT NULL DEFAULT '',
    sort_order           INTEGER DEFAULT NULL,
    archived             INTEGER NOT NULL DEFAULT 0,
    created_at           TEXT NOT NULL,
    updated_at           TEXT NOT NULL
)",
    "CREATE TABLE project_workspaces (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id           TEXT NOT NULL REFERENCES project_projects(id) ON DELETE CASCADE,
    workspace_id         TEXT NOT NULL,
    ws_path              TEXT NOT NULL,
    member_role          TEXT NOT NULL CHECK (member_role IN ('main', 'worktree')),
    bound_at             TEXT NOT NULL,
    created_at           TEXT NOT NULL,
    UNIQUE (project_id, member_role, ws_path),
    UNIQUE (ws_path)
)",
    "CREATE UNIQUE INDEX idx_project_workspaces_main ON project_workspaces(project_id) WHERE member_role = 'main'",
    "CREATE INDEX idx_project_workspaces_ws ON project_workspaces(workspace_id, project_id)",
    "CREATE TABLE project_bugs (
    id                 TEXT PRIMARY KEY,
    project_key        TEXT NOT NULL,
    summary            TEXT NOT NULL,
    bug_desc           TEXT NOT NULL,
    trigger_desc       TEXT NOT NULL,
    expected           TEXT NOT NULL,
    actual             TEXT NOT NULL,
    suspected          TEXT,
    error_type         TEXT,
    bug_status         TEXT NOT NULL DEFAULT 'open'
                       CHECK (bug_status IN ('open', 'fixed', 'unresolved')),
    commit_hash        TEXT,
    worktree           TEXT,
    branch             TEXT,
    unresolved_reason  TEXT,
    fix_approach       TEXT,
    source_task_id     TEXT,
    recurrence_of      TEXT,
    container_slug     TEXT,
    report_session_id  TEXT,
    fix_session_id     TEXT,
    fixer              TEXT,
    reporter           TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
)",
    "CREATE INDEX idx_project_bugs_status ON project_bugs(bug_status, created_at)",
];

const V2_STATEMENTS: [&str; 6] = [
    "CREATE TABLE project_bug_revisions (
    bug_id               TEXT NOT NULL,
    revised_at           TEXT NOT NULL,
    revision_seq         INTEGER NOT NULL,
    fields_changed_json  TEXT NOT NULL,
    note                 TEXT NOT NULL,
    session_id           TEXT,
    PRIMARY KEY (bug_id, revision_seq)
)",
    "CREATE TABLE project_bugs_v2 (
    id                 TEXT PRIMARY KEY,
    project_key        TEXT NOT NULL,
    summary            TEXT NOT NULL,
    bug_desc           TEXT NOT NULL,
    trigger_desc       TEXT NOT NULL,
    expected           TEXT NOT NULL,
    actual             TEXT NOT NULL,
    suspected          TEXT,
    error_type         TEXT,
    bug_status         TEXT NOT NULL DEFAULT 'open'
                       CHECK (bug_status IN ('open', 'fixed', 'unresolved', 'closed')),
    commit_hash        TEXT,
    worktree           TEXT,
    branch             TEXT,
    unresolved_reason  TEXT,
    fix_approach       TEXT,
    close_kind         TEXT CHECK (close_kind IN ('not-a-bug', 'duplicate', 'wont-fix')),
    close_reason       TEXT,
    duplicate_of       TEXT,
    source_task_id     TEXT,
    recurrence_of      TEXT,
    container_slug     TEXT,
    report_session_id  TEXT,
    fix_session_id     TEXT,
    fixer              TEXT,
    reporter           TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
)",
    "INSERT INTO project_bugs_v2 (
    id, project_key, summary, bug_desc, trigger_desc, expected, actual, suspected, error_type,
    bug_status, commit_hash, worktree, branch, unresolved_reason, fix_approach,
    close_kind, close_reason, duplicate_of,
    source_task_id, recurrence_of, container_slug, report_session_id, fix_session_id, fixer,
    reporter, created_at, updated_at
) SELECT
    id, project_key, summary, bug_desc, trigger_desc, expected, actual, suspected, error_type,
    bug_status, commit_hash, worktree, branch, unresolved_reason, fix_approach,
    NULL, NULL, NULL,
    source_task_id, recurrence_of, container_slug, report_session_id, fix_session_id, fixer,
    reporter, created_at, updated_at
  FROM project_bugs",
    "DROP TABLE project_bugs",
    "ALTER TABLE project_bugs_v2 RENAME TO project_bugs",
    "CREATE INDEX idx_project_bugs_status ON project_bugs(bug_status, created_at)",
];

/// project 域开库入口：机制与拒绝语义由 forge-db 的开库代码承担，
/// 两种拒开收敛为本域 typed 错误码（指纹不符、版本超限），均零写入。
pub fn open_project_db(
    file: &std::path::Path,
    backup_date: &str,
) -> Result<rusqlite::Connection, ProjectError> {
    forge_db::open_database(file, PROJECT_DOMAIN, &project_migrations(), backup_date).map_err(|e| {
        use forge_db::OpenError;
        match e {
            OpenError::DigestMismatch { version, .. } => {
                ProjectError::MigrationDigestMismatch { version }
            }
            OpenError::VersionAhead { found, max } => {
                ProjectError::SchemaVersionAhead { found, max }
            }
            other => ProjectError::DbOpen(other.to_string()),
        }
    })
}

#[must_use]
pub fn project_migrations() -> Vec<Migration> {
    vec![
        Migration {
            version: 1,
            statements: V1_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
        Migration {
            version: 2,
            statements: V2_STATEMENTS.iter().map(|s| (*s).to_owned()).collect(),
        },
    ]
}
