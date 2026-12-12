use forge_db::open_database;
use forge_spec::machines::ObjectiveStatus;
use forge_spec::milestone::{CreateMilestoneInput, MilestoneService, TransitionMilestoneInput};
use forge_spec::roadmap::{CreateRoadmapInput, RoadmapService};
use forge_spec::specs::TransitionActor;

const KEY: &str = "Z-project-demo@deadbeef";

#[cfg(test)]
fn ts_at(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_768_000_000 + seconds, 0).expect("常数时间戳构造失败")
}

struct Harness {
    _dir: tempfile::TempDir,
    conn: rusqlite::Connection,
}

#[cfg(test)]
impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("spec.db");
        let conn = open_database(
            &file,
            forge_spec::migrations::SPEC_DOMAIN,
            &forge_spec::migrations::spec_migrations(),
            "2026-01-01",
        )
        .expect("open db");
        Self { _dir: dir, conn }
    }

    fn service(&self) -> MilestoneService<'_> {
        MilestoneService::new(&self.conn)
    }

    fn create_roadmap(&self, slug: &str) -> forge_spec::repos::RoadmapRow {
        RoadmapService::new(&self.conn)
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: KEY.to_owned(),
                    slug: slug.to_owned(),
                    title: "演示路线图".to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                ts_at(0),
            )
            .expect("create roadmap")
    }

    fn create_milestone(&self, roadmap_id: &str, title: &str) -> forge_spec::repos::MilestoneRow {
        self.service()
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap_id.to_owned(),
                    title: title.to_owned(),
                    brief: None,
                    ac_entries: None,
                },
                ts_at(10),
            )
            .expect("create milestone")
    }

    fn complete(&self, milestone_id: &str, seconds: i64) {
        let svc = self.service();
        svc.transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone_id.to_owned(),
                to: ObjectiveStatus::AwaitingAcceptance,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(seconds),
        )
        .expect("accept milestone");
        svc.transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone_id.to_owned(),
                to: ObjectiveStatus::Completed,
                note: None,
                actor: TransitionActor::Ui,
            },
            ts_at(seconds),
        )
        .expect("complete milestone");
    }

    fn milestone_status(&self, milestone_id: &str) -> String {
        self.conn
            .query_row(
                "SELECT milestone_status FROM spec_milestones WHERE id = ?1",
                [milestone_id],
                |r| r.get::<_, String>(0),
            )
            .expect("milestone_status")
    }

    fn roadmap_status(&self, roadmap_id: &str) -> String {
        self.conn
            .query_row(
                "SELECT roadmap_status FROM spec_roadmaps WHERE id = ?1",
                [roadmap_id],
                |r| r.get::<_, String>(0),
            )
            .expect("roadmap_status")
    }

    fn ledger(&self, entity_kind: &str, entity_id: &str) -> Vec<(String, String, String)> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT from_status, to_status, actor FROM spec_transitions
                 WHERE entity_kind = ?1 AND entity_id = ?2 ORDER BY created_at, id",
            )
            .expect("prepare");
        stmt.query_map([entity_kind, entity_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect")
    }
}

#[test]
fn first_milestone_starts_on_creation() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let m = h.create_milestone(&roadmap.id, "里程碑一");
    assert_eq!(h.milestone_status(&m.id), "in_progress");
    assert_eq!(
        h.ledger("milestone", &m.id),
        vec![(
            "pending".to_owned(),
            "in_progress".to_owned(),
            "plugin-tool".to_owned(),
        )]
    );
    let second = h.create_milestone(&roadmap.id, "里程碑二");
    assert_eq!(h.milestone_status(&second.id), "pending");
    assert_eq!(h.ledger("milestone", &second.id), Vec::new());
}

#[test]
fn roadmap_starts_when_first_milestone_created() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    assert_eq!(h.roadmap_status(&roadmap.id), "pending");
    h.create_milestone(&roadmap.id, "里程碑一");
    assert_eq!(h.roadmap_status(&roadmap.id), "in_progress");
    assert_eq!(
        h.ledger("roadmap", &roadmap.id),
        vec![(
            "pending".to_owned(),
            "in_progress".to_owned(),
            "plugin-tool".to_owned(),
        )]
    );
}

#[test]
fn completing_milestone_starts_successor_in_same_transaction() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let b = h.create_milestone(&roadmap.id, "乙");
    h.complete(&a.id, 20);
    assert_eq!(h.milestone_status(&b.id), "in_progress");
    assert_eq!(
        h.ledger("milestone", &b.id),
        vec![(
            "pending".to_owned(),
            "in_progress".to_owned(),
            "ui".to_owned(),
        )]
    );
    let c = h.create_milestone(&roadmap.id, "丙");
    assert_eq!(h.milestone_status(&c.id), "pending");
    h.complete(&b.id, 30);
    assert_eq!(h.milestone_status(&c.id), "in_progress");
}

#[test]
fn roadmap_enters_awaiting_acceptance_when_all_completed() {
    let h = Harness::new();
    let roadmap = h.create_roadmap("demo");
    let a = h.create_milestone(&roadmap.id, "甲");
    let b = h.create_milestone(&roadmap.id, "乙");
    h.complete(&a.id, 20);
    assert_eq!(h.roadmap_status(&roadmap.id), "in_progress");
    h.complete(&b.id, 30);
    assert_eq!(h.roadmap_status(&roadmap.id), "awaiting_acceptance");
    assert_eq!(
        h.ledger("roadmap", &roadmap.id)[1],
        (
            "in_progress".to_owned(),
            "awaiting_acceptance".to_owned(),
            "ui".to_owned(),
        )
    );
}
