use rusqlite::Connection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSummary {
    pub project_key: String,
    pub title: String,
    pub workdir: Option<String>,
}

pub fn list_projects(conn: &Connection) -> rusqlite::Result<Vec<ProjectSummary>> {
    let mut statement = conn.prepare(
        "SELECT p.project_key, p.title, w.ws_path
         FROM project_projects p
         LEFT JOIN project_workspaces w
           ON w.project_id = p.id AND w.member_role = 'main'
         ORDER BY (p.sort_order IS NULL) ASC, p.sort_order ASC, p.project_key ASC",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(ProjectSummary {
            project_key: row.get("project_key")?,
            title: row.get("title")?,
            workdir: row.get("ws_path")?,
        })
    })?;
    rows.collect()
}
