use rusqlite::{Connection, OptionalExtension as _};

use crate::repos::BugStatus;
use crate::service::{BugService, BugStatsInput};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectPaths {
    pub forge_dir: String,
    pub worktree_dir: String,
}

pub fn project_paths(
    conn: &Connection,
    project_key: &str,
) -> rusqlite::Result<Option<ProjectPaths>> {
    conn.query_row(
        "SELECT forge_dir, worktree_dir FROM project_projects WHERE project_key = ?1",
        [project_key],
        |row| {
            Ok(ProjectPaths {
                forge_dir: row.get(0)?,
                worktree_dir: row.get(1)?,
            })
        },
    )
    .optional()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountsSource {
    BugKernel,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSummary {
    pub project_key: String,
    pub title: String,
    pub workdir: Option<String>,
    pub pending_decisions: u64,
    pub open_bugs: u64,
    pub open_bugs_source: CountsSource,
    pub running_workers: u64,
}

#[derive(Default)]
pub struct ProjectCounters<'a> {
    pub pending_counts: Option<&'a dyn Fn(&str) -> u64>,
    pub open_bugs: Option<&'a BugService>,
    pub worker_counts: Option<&'a dyn Fn(&str) -> u64>,
}

impl std::fmt::Debug for ProjectCounters<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectCounters")
            .field("open_bugs", &self.open_bugs)
            .finish_non_exhaustive()
    }
}

pub fn list_projects(
    conn: &Connection,
    counters: &ProjectCounters<'_>,
) -> rusqlite::Result<Vec<ProjectSummary>> {
    let mut statement = conn.prepare(
        "SELECT p.project_key, p.title,
                COALESCE(NULLIF(w.ws_path, ''), NULLIF(p.worktree_dir, '')) AS ws_path
         FROM project_projects p
         LEFT JOIN project_workspaces w
           ON w.project_id = p.id AND w.member_role = 'main'
         ORDER BY (p.sort_order IS NULL) ASC, p.sort_order ASC, p.project_key ASC",
    )?;
    let rows = statement.query_map([], |row| {
        let project_key: String = row.get("project_key")?;
        let (open_bugs, open_bugs_source) = open_bug_count(counters.open_bugs, &project_key);
        Ok(ProjectSummary {
            pending_decisions: count_of(counters.pending_counts, &project_key),
            open_bugs,
            open_bugs_source,
            running_workers: count_of(counters.worker_counts, &project_key),
            project_key,
            title: row.get("title")?,
            workdir: row.get("ws_path")?,
        })
    })?;
    rows.collect()
}

fn count_of(counter: Option<&dyn Fn(&str) -> u64>, project_key: &str) -> u64 {
    counter.map_or(0, |count| count(project_key))
}

fn open_bug_count(service: Option<&BugService>, project_key: &str) -> (u64, CountsSource) {
    let Some(service) = service else {
        return (0, CountsSource::Unavailable);
    };
    let input = BugStatsInput {
        project_key,
        status: &[BugStatus::Open],
        search: None,
        error_types: &[],
        recurrence_only: None,
    };
    match service.bug_stats(&input) {
        Ok(stats) => (
            stats.by_status.get(&BugStatus::Open).copied().unwrap_or(0),
            CountsSource::BugKernel,
        ),
        Err(_) => (0, CountsSource::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::{PROJECT_DOMAIN, project_migrations};
    use forge_db::open_database;

    #[test]
    fn project_paths_returns_some_when_present_and_none_when_absent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = open_database(
            &dir.path().join("project.db"),
            PROJECT_DOMAIN,
            &project_migrations(),
            "2026-01-15",
        )
        .expect("open db");
        conn.execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('id-1', 'proj-a', 'Project A', '/ws/a/.forge', 0, '/ws/a-wt', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("insert project");

        assert_eq!(
            project_paths(&conn, "proj-a").expect("query proj-a"),
            Some(ProjectPaths {
                forge_dir: "/ws/a/.forge".to_owned(),
                worktree_dir: "/ws/a-wt".to_owned(),
            })
        );
        assert_eq!(project_paths(&conn, "absent").expect("query absent"), None);
    }

    #[test]
    fn list_projects_falls_back_to_worktree_dir_when_workspace_absent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let conn = open_database(
            &dir.path().join("project.db"),
            PROJECT_DOMAIN,
            &project_migrations(),
            "2026-01-15",
        )
        .expect("open db");
        conn.execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('id-1', 'proj-a', 'Project A', '/ws/a/.forge', 0, '/ws/a', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [],
        )
        .expect("insert project");

        let rows = list_projects(&conn, &ProjectCounters::default()).expect("list projects");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].workdir.as_deref(), Some("/ws/a"));
    }
}
