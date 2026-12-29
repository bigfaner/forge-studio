#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::path::Path;

use forge_db::Migration;
use forge_db::digest_of;
use forge_project::migrations::PROJECT_DOMAIN;
use forge_project::migrations::open_project_db;
use forge_project::migrations::project_migrations;

pub(crate) const DIGEST_V1: &str =
    "12c2716a2f9f45efbefdc867206277351e0353324dc571afca990785762b6d6d";
pub(crate) const DIGEST_V2: &str =
    "e59bb774c1494976ed23f31cdbecdfcf08b5f7322eab2dbb5db605e001a90972";

pub(crate) const BACKUP_DATE: &str = "2026-01-01";

pub(crate) const PROJECT_TABLES: [&str; 4] = [
    "project_projects",
    "project_workspaces",
    "project_bugs",
    "project_bug_revisions",
];

pub(crate) const PROJECT_PROJECTS_COLUMNS: [&str; 10] = [
    "id",
    "project_key",
    "title",
    "forge_dir",
    "forge_dir_external",
    "worktree_dir",
    "sort_order",
    "archived",
    "created_at",
    "updated_at",
];

pub(crate) const PROJECT_WORKSPACES_COLUMNS: [&str; 7] = [
    "id",
    "project_id",
    "workspace_id",
    "ws_path",
    "member_role",
    "bound_at",
    "created_at",
];

pub(crate) const PROJECT_BUGS_COLUMNS: [&str; 27] = [
    "id",
    "project_key",
    "summary",
    "bug_desc",
    "trigger_desc",
    "expected",
    "actual",
    "suspected",
    "error_type",
    "bug_status",
    "commit_hash",
    "worktree",
    "branch",
    "unresolved_reason",
    "fix_approach",
    "close_kind",
    "close_reason",
    "duplicate_of",
    "source_task_id",
    "recurrence_of",
    "container_slug",
    "report_session_id",
    "fix_session_id",
    "fixer",
    "reporter",
    "created_at",
    "updated_at",
];

pub(crate) const PROJECT_BUG_REVISIONS_COLUMNS: [&str; 6] = [
    "bug_id",
    "revised_at",
    "revision_seq",
    "fields_changed_json",
    "note",
    "session_id",
];

#[cfg(test)]
pub(crate) fn open_project_fixture_db(
    file: &Path,
) -> Result<rusqlite::Connection, forge_project::ProjectError> {
    open_project_db(file, BACKUP_DATE)
}

#[cfg(test)]
pub(crate) fn reopen(file: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(file).expect("reopen db")
}

pub(crate) fn statement_digests(migrations: &[Migration]) -> Vec<String> {
    migrations
        .iter()
        .map(|m| digest_of(&m.statements))
        .collect()
}

#[cfg(test)]
pub(crate) fn version_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<i64> {
    let mut statement = conn
        .prepare("SELECT version FROM schema_meta WHERE domain = ?1 ORDER BY version")
        .expect("prepare version rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| row.get(0))
        .expect("query version rows");
    rows.collect::<Result<Vec<_>, _>>().expect("version rows")
}

#[cfg(test)]
pub(crate) fn digest_rows(conn: &rusqlite::Connection, domain: &str) -> Vec<(i64, String)> {
    let mut statement = conn
        .prepare("SELECT version, digest FROM migration_digests WHERE domain = ?1 ORDER BY version")
        .expect("prepare digest rows");
    let rows = statement
        .query_map(rusqlite::params![domain], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("query digest rows");
    rows.collect::<Result<Vec<_>, _>>().expect("digest rows")
}

#[cfg(test)]
pub(crate) fn table_columns(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("prepare table_info");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .expect("query table_info");
    rows.collect::<Result<Vec<_>, _>>().expect("table columns")
}

pub(crate) fn expected_digest_rows() -> Vec<(i64, String)> {
    vec![(1, DIGEST_V1.to_owned()), (2, DIGEST_V2.to_owned())]
}

pub(crate) fn expected_columns_of(table: &str) -> Vec<String> {
    let names: &[&str] = match table {
        "project_projects" => &PROJECT_PROJECTS_COLUMNS,
        "project_workspaces" => &PROJECT_WORKSPACES_COLUMNS,
        "project_bugs" => &PROJECT_BUGS_COLUMNS,
        "project_bug_revisions" => &PROJECT_BUG_REVISIONS_COLUMNS,
        other => unreachable!("unknown project table: {other}"),
    };
    names.iter().map(|name| (*name).to_owned()).collect()
}

pub(crate) fn domain_ledger_snapshot(file: &Path) -> (Vec<i64>, Vec<(i64, String)>) {
    let conn = reopen(file);
    (
        version_rows(&conn, PROJECT_DOMAIN),
        digest_rows(&conn, PROJECT_DOMAIN),
    )
}

pub(crate) fn migrations_digests() -> Vec<String> {
    statement_digests(&project_migrations())
}

#[cfg(test)]
pub(crate) mod write_fixtures {
    use std::path::Path;
    use std::sync::Arc;

    use chrono::TimeZone;
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_project::service::{BugService, RecordBugInput, SessionContext, UpdateBugInput};

    use super::reopen;

    pub(crate) const FX_PROJECT: &str = "fx-project";

    pub(crate) fn fx_db_file(dir: &Path) -> std::path::PathBuf {
        dir.join("db").join("forge").join("forge.db")
    }

    pub(crate) fn bug_count(file: &Path) -> i64 {
        scalar(&reopen(file), "SELECT COUNT(*) FROM project_bugs")
    }

    pub(crate) fn revision_count(file: &Path) -> i64 {
        scalar(&reopen(file), "SELECT COUNT(*) FROM project_bug_revisions")
    }

    fn scalar(conn: &rusqlite::Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0))
            .expect("scalar count query")
    }

    pub(crate) fn list_revision_seqs(conn: &rusqlite::Connection, bug_id: &str) -> Vec<i64> {
        let mut statement = conn
        .prepare("SELECT revision_seq FROM project_bug_revisions WHERE bug_id = ?1 ORDER BY revision_seq")
        .expect("prepare revision seqs");
        let rows = statement
            .query_map([bug_id], |row| row.get(0))
            .expect("query revision seqs");
        rows.collect::<Result<Vec<_>, _>>().expect("revision seqs")
    }

    pub(crate) struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> chrono::DateTime<chrono::Utc> {
            chrono::Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("fixed clock instant")
        }
    }

    /// git 缺席替身：所有命令都失败，验证 fail-soft 占位与留痕。
    pub(crate) struct GitlessRunner;

    impl CommandRunner for GitlessRunner {
        fn run(
            &self,
            _program: &str,
            _args: &[&str],
            _cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "git unavailable in fixture".to_owned(),
                timed_out: false,
            })
        }
    }

    /// 开临时文件库并预置 projects 行（project 行归属守卫的前置；projects 行
    /// 写径属 studio-read-faces，此处按夹具允许面预置，bugs 与 revisions 只走写径）。
    pub(crate) fn open_service(dir: &Path) -> BugService {
        let service = BugService::open(dir, Arc::new(GitlessRunner), Arc::new(FixedClock))
            .expect("open fixture service");
        let conn = service.shared_conn();
        let guard = conn.lock().expect("fixture conn lock");
        guard
        .execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('fx-project-id', ?1, 'Fixture Project', '', 0, '', 0, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            rusqlite::params![FX_PROJECT],
        )
        .expect("seed fixture project row");
        drop(guard);
        service
    }

    pub(crate) fn seed_project_row(service: &BugService) {
        let conn = service.shared_conn();
        let guard = conn.lock().expect("fixture conn lock");
        guard
        .execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('fx-project-id', ?1, 'Fixture Project', '', 0, '', 0, '2026-01-01T00:00:00+00:00', '2026-01-01T00:00:00+00:00')",
            rusqlite::params![FX_PROJECT],
        )
        .expect("seed fixture project row");
    }

    pub(crate) fn fx_session(reporter: &str, session_id: &str) -> SessionContext {
        SessionContext {
            reporter_override: Some(reporter.to_owned()),
            session_id: Some(session_id.to_owned()),
        }
    }

    pub(crate) fn fx_record_input(summary: &str, error_type: Option<&str>) -> RecordBugInput {
        RecordBugInput {
            project_key: FX_PROJECT.to_owned(),
            summary: summary.to_owned(),
            bug_desc: format!("desc of {summary}"),
            trigger_desc: format!("trigger of {summary}"),
            expected: format!("expected of {summary}"),
            actual: format!("actual of {summary}"),
            suspected: None,
            error_type: error_type.map(str::to_owned),
            recurrence_of: None,
            source_task_id: None,
            container_slug: None,
            branch: None,
            commit_hash: None,
        }
    }

    /// 20+ 个 error_type 标签的登记集（label-01..label-22，含重复以形成频次序）。
    pub(crate) fn fx_bug_types_20(service: &BugService) -> Vec<String> {
        let labels: Vec<&str> = std::iter::repeat_n("timeout", 4)
            .chain(std::iter::repeat_n("lint", 3))
            .chain((1..=15).map(|i| match i {
                1 => "borrow",
                2 => "race",
                3 => "deadlock",
                4 => "io",
                5 => "parse",
                6 => "schema",
                7 => "migration",
                8 => "auth",
                9 => "net",
                10 => "ui",
                11 => "alloc",
                12 => "path",
                13 => "encoding",
                14 => "config",
                _ => "schedule",
            }))
            .chain(["RustBorrow", "rust-borrow"])
            .collect();
        assert!(labels.len() >= 20);
        labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let input = fx_record_input(&format!("bug {index:02}"), Some(label));
                service
                    .record_bug(&input, &fx_session("fx-reporter", "fx-session"))
                    .expect("fixture record")
                    .card
                    .row
                    .id
            })
            .collect()
    }

    /// 分页验证夹具：登记 count 条同构 bug（summary 序号递增）。
    pub(crate) fn fx_bugs_n(service: &BugService, count: usize) {
        for index in 0..count {
            let input = fx_record_input(&format!("paged bug {index:03}"), None);
            service
                .record_bug(&input, &fx_session("fx-reporter", "fx-session"))
                .expect("fixture record");
        }
    }

    /// 两条复发链：root1 → child1 → grand1 与 root2 → child2，返回全部 id（根在前）。
    pub(crate) fn fx_recurrence_chain(service: &BugService) -> Vec<String> {
        let root1 = service
            .record_bug(
                &fx_record_input("root one", Some("chain")),
                &fx_session("fx", "fx"),
            )
            .expect("record root1")
            .card
            .row
            .id;
        let child1 = fx_record_recurrence(service, "child one", &root1);
        let grand1 = fx_record_recurrence(service, "grand child", &child1);
        let root2 = service
            .record_bug(
                &fx_record_input("root two", Some("chain")),
                &fx_session("fx", "fx"),
            )
            .expect("record root2")
            .card
            .row
            .id;
        let child2 = fx_record_recurrence(service, "child two", &root2);
        vec![root1, child1, grand1, root2, child2]
    }

    /// 三终态各一条（fixed / unresolved / closed），fixed 走 gitless fail-soft 占位。
    pub(crate) fn fx_bug_states(service: &BugService) -> [String; 3] {
        use forge_project::repos::CloseKind;
        use forge_project::service::{BugOutcome, ResolveBugInput};

        let fixed = service
            .record_bug(
                &fx_record_input("state fixed", Some("state")),
                &fx_session("fx", "fx"),
            )
            .expect("record fixed")
            .card
            .row
            .id;
        service
            .resolve_bug(
                &ResolveBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: fixed.clone(),
                    outcome: BugOutcome::Fixed,
                    commit_hash: Some("0".repeat(40)),
                    fix_approach: Some("minimal patch".to_owned()),
                    ..ResolveBugInput {
                        project_key: FX_PROJECT.to_owned(),
                        bug_id: fixed.clone(),
                        outcome: BugOutcome::Fixed,
                        commit_hash: None,
                        fix_approach: None,
                        unresolved_reason: None,
                        close_kind: None,
                        close_reason: None,
                        duplicate_of: None,
                    }
                },
                &fx_session("fx", "fx-fixer"),
            )
            .expect("resolve fixed");
        let unresolved = service
            .record_bug(
                &fx_record_input("state unresolved", Some("state")),
                &fx_session("fx", "fx"),
            )
            .expect("record unresolved")
            .card
            .row
            .id;
        service
            .resolve_bug(
                &ResolveBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: unresolved.clone(),
                    outcome: BugOutcome::Unresolved,
                    unresolved_reason: Some("cannot reproduce".to_owned()),
                    ..ResolveBugInput {
                        project_key: FX_PROJECT.to_owned(),
                        bug_id: unresolved.clone(),
                        outcome: BugOutcome::Unresolved,
                        commit_hash: None,
                        fix_approach: None,
                        unresolved_reason: None,
                        close_kind: None,
                        close_reason: None,
                        duplicate_of: None,
                    }
                },
                &fx_session("fx", "fx"),
            )
            .expect("resolve unresolved");
        let closed = service
            .record_bug(
                &fx_record_input("state closed", Some("state")),
                &fx_session("fx", "fx"),
            )
            .expect("record closed")
            .card
            .row
            .id;
        service
            .resolve_bug(
                &ResolveBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: closed.clone(),
                    outcome: BugOutcome::Closed,
                    close_kind: Some(CloseKind::NotABug),
                    close_reason: Some("works as intended".to_owned()),
                    ..ResolveBugInput {
                        project_key: FX_PROJECT.to_owned(),
                        bug_id: closed.clone(),
                        outcome: BugOutcome::Closed,
                        commit_hash: None,
                        fix_approach: None,
                        unresolved_reason: None,
                        close_kind: None,
                        close_reason: None,
                        duplicate_of: None,
                    }
                },
                &fx_session("fx", "fx"),
            )
            .expect("resolve closed");
        [fixed, unresolved, closed]
    }

    fn fx_record_recurrence(service: &BugService, summary: &str, recurrence_of: &str) -> String {
        let mut input = fx_record_input(summary, Some("chain"));
        input.recurrence_of = Some(recurrence_of.to_owned());
        service
            .record_bug(&input, &fx_session("fx", "fx"))
            .expect("fixture recurrence record")
            .card
            .row
            .id
    }

    /// 经 update_bug 落两笔修订：先整体替换 summary，再追加 actual 段。
    pub(crate) fn fx_bug_revisions(service: &BugService) -> String {
        let bug_id = service
            .record_bug(
                &fx_record_input("revision target", Some("rev")),
                &fx_session("fx", "fx"),
            )
            .expect("record revision target")
            .card
            .row
            .id;
        service
            .update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: bug_id.clone(),
                    note: "first note".to_owned(),
                    summary: Some("revised summary".to_owned()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
            .expect("first revision");
        service
            .update_bug(
                &UpdateBugInput {
                    project_key: FX_PROJECT.to_owned(),
                    bug_id: bug_id.clone(),
                    note: "second note".to_owned(),
                    actual: Some("appended finding".to_owned()),
                    ..UpdateBugInput::default()
                },
                &fx_session("fx", "fx"),
            )
            .expect("second revision");
        bug_id
    }
}
