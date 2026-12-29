//! 路线图服务契约测试：按参照 `plugins/spec/tests` 同径转写——真实临时库（v1→v3 全迁移），
//! 达成派生读面与流转事务断言查表核。

use forge_db::open_database;
use forge_spec::errors::SpecErrorCode;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::repos::{AcEntry, Repos, SpecRow};
use forge_spec::roadmap::{
    AcEntryInput, CreateRoadmapInput, RoadmapService, TransitionRoadmapInput, UpdateRoadmapInput,
};
use forge_spec::specs::TransitionActor;

mod support;

use support::seed_spec_status;

const KEY: &str = "Z-project-demo@deadbeef";
const TS: &str = "2026-11-18T00:00:00.000Z";
const NOW: chrono::DateTime<chrono::Utc> = match chrono::DateTime::from_timestamp(1_768_000_000, 0)
{
    Some(t) => t,
    None => panic!("常数时间戳构造失败"),
};

fn ts_at(seconds: i64) -> chrono::DateTime<chrono::Utc> {
    NOW + chrono::Duration::seconds(seconds)
}

/// 时间戳库内拼写（ISO-8601 毫秒 Z 结尾）。
fn ts_text(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// 测试骨架：临时文件库（v1→v3 全迁移）。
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

    fn service(&self) -> RoadmapService<'_> {
        RoadmapService::new(&self.conn)
    }

    fn repos(&self) -> Repos<'_> {
        Repos::new(&self.conn)
    }

    fn scalar(&self, sql: &str) -> String {
        self.conn
            .query_row(sql, [], |r| r.get::<_, String>(0))
            .expect("scalar")
    }

    fn count(&self, sql: &str) -> i64 {
        self.conn
            .query_row(sql, [], |r| r.get::<_, i64>(0))
            .expect("count")
    }
}

/// 两条 AC：一条带显式 id、一条缺席 id（服务层生成）。
fn ac_entries() -> Vec<AcEntryInput> {
    vec![
        AcEntryInput {
            id: Some("ac-1".to_owned()),
            criterion: "路线图可创建".to_owned(),
            address: None,
        },
        AcEntryInput {
            id: None,
            criterion: "路线图可更新".to_owned(),
            address: None,
        },
    ]
}

fn create_input(slug: &str) -> CreateRoadmapInput {
    CreateRoadmapInput {
        project_key: KEY.to_owned(),
        slug: slug.to_owned(),
        title: "演示路线图".to_owned(),
        brief: Some("目标简报".to_owned()),
        ac_entries: Some(ac_entries()),
    }
}

/// 种子挂链 spec 行（直插仓储，规避规格服务径的文档写缝依赖）。
#[cfg(test)]
fn seed_spec(h: &Harness, id: &str, slug: &str, milestone_id: &str) {
    let row = SpecRow {
        id: id.to_owned(),
        slug: slug.to_owned(),
        title: slug.to_owned(),
        status: SpecStatus::InProgress,
        tiers: vec![],
        project_key: KEY.to_owned(),
        milestone_id: Some(milestone_id.to_owned()),
        created_at: TS.to_owned(),
        updated_at: TS.to_owned(),
    };
    h.repos().specs.insert(&row).expect("seed spec");
}

#[test]
fn create_roadmap_writes_pending_row_with_normalized_ac() {
    let h = Harness::new();
    let row = h
        .service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    assert_eq!(row.status, ObjectiveStatus::Pending);
    assert_eq!(row.slug, "demo");
    assert_eq!(row.title, "演示路线图");
    assert_eq!(row.brief.as_deref(), Some("目标简报"));
    assert_eq!(row.ac_json.len(), 2);
    assert_eq!(row.ac_json[0].id, "ac-1");
    assert_eq!(row.ac_json[1].criterion, "路线图可更新");
    assert!(row.ac_json[1].id.len() == 36, "缺席 id 应由服务层生成");
    assert_eq!(row.created_at, row.updated_at);
    // 无 AC 清单 → 空 ac_json。
    let mut input = create_input("bare");
    input.ac_entries = None;
    let bare = h
        .service()
        .create_roadmap(&input, NOW)
        .expect("create bare");
    assert_eq!(bare.ac_json, Vec::new());
}

#[test]
fn create_roadmap_rejects_duplicate_slug_within_project() {
    let h = Harness::new();
    h.service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("first");
    let err = h
        .service()
        .create_roadmap(&create_input("demo"), ts_at(1))
        .expect_err("duplicate slug");
    assert_eq!(err.code, SpecErrorCode::DuplicateSlug);
    assert_eq!(h.count("SELECT COUNT(*) FROM spec_roadmaps"), 1);
}

#[test]
fn create_roadmap_rejects_invalid_ac_entries() {
    let h = Harness::new();
    let cases: Vec<(&str, Vec<AcEntryInput>)> = vec![
        (
            "带 address 的 roadmap 侧条目",
            vec![AcEntryInput {
                id: Some("ac-1".to_owned()),
                criterion: "判据".to_owned(),
                address: Some("ms-ac-1".to_owned()),
            }],
        ),
        (
            "criterion 空白",
            vec![AcEntryInput {
                id: Some("ac-1".to_owned()),
                criterion: "   ".to_owned(),
                address: None,
            }],
        ),
        (
            "id 数组内重复",
            vec![
                AcEntryInput {
                    id: Some("ac-1".to_owned()),
                    criterion: "一".to_owned(),
                    address: None,
                },
                AcEntryInput {
                    id: Some("ac-1".to_owned()),
                    criterion: "二".to_owned(),
                    address: None,
                },
            ],
        ),
        (
            "id 空白",
            vec![AcEntryInput {
                id: Some("  ".to_owned()),
                criterion: "判据".to_owned(),
                address: None,
            }],
        ),
    ];
    for (why, entries) in cases {
        let mut input = create_input("demo");
        input.ac_entries = Some(entries);
        let err = h.service().create_roadmap(&input, NOW).expect_err(why);
        assert_eq!(err.code, SpecErrorCode::AcInvalid, "case: {why}");
        assert_eq!(h.count("SELECT COUNT(*) FROM spec_roadmaps"), 0, "{why}");
    }
}

#[test]
fn update_roadmap_patches_only_given_fields() {
    let h = Harness::new();
    let created = h
        .service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    let updated = h
        .service()
        .update_roadmap(
            &UpdateRoadmapInput {
                project_key: KEY.to_owned(),
                slug: "demo".to_owned(),
                title: Some("新标题".to_owned()),
                brief: None,
                ac_entries: Some(vec![AcEntryInput {
                    id: Some("ac-x".to_owned()),
                    criterion: "新判据".to_owned(),
                    address: None,
                }]),
            },
            ts_at(10),
        )
        .expect("update");
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.title, "新标题");
    assert_eq!(updated.brief.as_deref(), Some("目标简报"), "brief 缺席不动");
    assert_eq!(updated.ac_json.len(), 1);
    assert_eq!(updated.ac_json[0].id, "ac-x");
    assert_eq!(updated.updated_at, ts_text(ts_at(10)));
    assert_eq!(updated.created_at, created.created_at);
    // 缺席字段全不动。
    let untouched = h
        .service()
        .update_roadmap(
            &UpdateRoadmapInput {
                project_key: KEY.to_owned(),
                slug: "demo".to_owned(),
                title: None,
                brief: None,
                ac_entries: None,
            },
            ts_at(20),
        )
        .expect("update");
    assert_eq!(untouched.title, "新标题");
    assert_eq!(untouched.ac_json.len(), 1);
}

#[test]
fn update_roadmap_rejects_unknown_slug_and_bad_ac() {
    let h = Harness::new();
    let err = h
        .service()
        .update_roadmap(
            &UpdateRoadmapInput {
                project_key: KEY.to_owned(),
                slug: "ghost".to_owned(),
                title: Some("x".to_owned()),
                brief: None,
                ac_entries: None,
            },
            NOW,
        )
        .expect_err("unknown slug");
    assert_eq!(err.code, SpecErrorCode::RoadmapUnknown);
    h.service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    let err = h
        .service()
        .update_roadmap(
            &UpdateRoadmapInput {
                project_key: KEY.to_owned(),
                slug: "demo".to_owned(),
                title: None,
                brief: None,
                ac_entries: Some(vec![AcEntryInput {
                    id: Some("ac-1".to_owned()),
                    criterion: String::new(),
                    address: None,
                }]),
            },
            NOW,
        )
        .expect_err("empty criterion");
    assert_eq!(err.code, SpecErrorCode::AcInvalid);
}

#[test]
fn transition_roadmap_two_writes_in_one_transaction() {
    let h = Harness::new();
    let row = h
        .service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    let updated = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: row.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(5),
        )
        .expect("transition");
    assert_eq!(updated.status, ObjectiveStatus::InProgress);
    assert_eq!(updated.updated_at, ts_text(ts_at(5)));
    assert_eq!(
        h.scalar("SELECT roadmap_status FROM spec_roadmaps WHERE id = 'x' OR 1 LIMIT 1")
            .as_str(),
        "in_progress"
    );
    let (kind, from, to, note, actor): (String, String, String, Option<String>, String) = h
        .conn
        .query_row(
            "SELECT entity_kind, from_status, to_status, note, actor FROM spec_transitions
             WHERE entity_kind = 'roadmap'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("ledger row");
    assert_eq!(kind, "roadmap");
    assert_eq!(from, "pending");
    assert_eq!(to, "in_progress");
    assert_eq!(note, None);
    assert_eq!(actor, "plugin-tool");
}

#[test]
fn transition_roadmap_rejects_illegal_edge_and_unknown_id() {
    let h = Harness::new();
    let row = h
        .service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    let err = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: row.id.clone(),
                to: ObjectiveStatus::Completed,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            NOW,
        )
        .expect_err("pending → completed 非法边");
    assert_eq!(err.code, SpecErrorCode::IllegalTransition);
    let err = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: "ghost".to_owned(),
                to: ObjectiveStatus::InProgress,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            NOW,
        )
        .expect_err("unknown roadmap id");
    assert_eq!(err.code, SpecErrorCode::RoadmapUnknown);
    assert_eq!(h.count("SELECT COUNT(*) FROM spec_transitions"), 0);
}

#[test]
fn transition_roadmap_note_required_edge_rejects_missing_note() {
    let h = Harness::new();
    let row = h
        .service()
        .create_roadmap(&create_input("demo"), NOW)
        .expect("create");
    for (to, seconds) in [
        (ObjectiveStatus::InProgress, 1),
        (ObjectiveStatus::AwaitingAcceptance, 2),
    ] {
        h.service()
            .transition_roadmap(
                &TransitionRoadmapInput {
                    roadmap_id: row.id.clone(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                ts_at(seconds),
            )
            .expect("forward transition");
    }
    let err = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: row.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: None,
                actor: TransitionActor::PluginTool,
            },
            ts_at(3),
        )
        .expect_err("note_required 边缺理由");
    assert_eq!(err.code, SpecErrorCode::RejectNoteRequired);
    assert_eq!(
        h.scalar("SELECT roadmap_status FROM spec_roadmaps WHERE id = 'x' OR 1 LIMIT 1"),
        "awaiting_acceptance",
        "拒绝时现值不动"
    );
    let blank = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: row.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: Some("   ".to_owned()),
                actor: TransitionActor::PluginTool,
            },
            ts_at(4),
        )
        .expect_err("空白理由同拒");
    assert_eq!(blank.code, SpecErrorCode::RejectNoteRequired);
    let ok = h
        .service()
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: row.id.clone(),
                to: ObjectiveStatus::InProgress,
                note: Some("验收退回理由".to_owned()),
                actor: TransitionActor::Ui,
            },
            ts_at(5),
        )
        .expect("退回成功");
    assert_eq!(ok.status, ObjectiveStatus::InProgress);
    let note: String = h
        .conn
        .query_row(
            "SELECT note FROM spec_transitions WHERE entity_kind = 'roadmap'
             AND to_status = 'in_progress' ORDER BY created_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("ledger note");
    assert_eq!(note, "验收退回理由");
}

#[test]
fn get_and_list_roadmaps() {
    let h = Harness::new();
    h.service()
        .create_roadmap(&create_input("a"), NOW)
        .expect("a");
    h.service()
        .create_roadmap(&create_input("b"), ts_at(1))
        .expect("b");
    let got = h
        .service()
        .get_roadmap(KEY, "a")
        .expect("get")
        .expect("present");
    assert_eq!(got.slug, "a");
    assert!(
        h.service()
            .get_roadmap(KEY, "ghost")
            .expect("get")
            .is_none()
    );
    let rows = h.service().list_roadmaps(KEY).expect("list");
    assert_eq!(
        rows.iter().map(|r| r.slug.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    // 跨项目不可见。
    let other = h
        .service()
        .list_roadmaps("Z-project-other@00000000")
        .expect("list");
    assert_eq!(other, Vec::new());
}

#[cfg(test)]
fn seed_roadmap_achievement_fixture(h: &Harness) {
    let repos = h.repos();
    repos
        .roadmaps
        .insert_seed("rm-1", KEY, "demo", "路线图", TS)
        .expect("seed roadmap");
    repos
        .milestones
        .insert_seed("ms-1", "rm-1", 1, "里程碑一", TS)
        .expect("seed ms1");
    repos
        .milestones
        .insert_seed("ms-2", "rm-1", 2, "里程碑二", TS)
        .expect("seed ms2");
    // 里程碑二 AC 带 address 指向 roadmap 的 ac-1；里程碑一 ac_json 零 address。
    h.conn
        .execute(
            "UPDATE spec_milestones SET ac_json = ?1 WHERE id = 'ms-2'",
            rusqlite::params![
                serde_json::to_string(&[AcEntry {
                    id: "ms-ac-1".to_owned(),
                    criterion: "里程碑二判据".to_owned(),
                    address: Some("ac-1".to_owned()),
                    met: None,
                }])
                .expect("ac json")
            ],
        )
        .expect("milestone ac_json");
    // 里程碑一挂链两条 spec，全部 completed；里程碑二挂链一条 pending。
    for (id, slug, ms, status) in [
        ("sp-1", "spec-a", "ms-1", SpecStatus::Completed),
        ("sp-2", "spec-b", "ms-1", SpecStatus::Completed),
        ("sp-3", "spec-c", "ms-2", SpecStatus::InProgress),
    ] {
        seed_spec(h, id, slug, ms);
        seed_spec_status(&h.conn, id, status, TS).expect("spec status");
    }
    // roadmap 侧挂 AC（与种子 roadmap 行同步写 ac_json，含生成 id 与 ac-1）。
    h.conn
        .execute(
            "UPDATE spec_roadmaps SET ac_json = ?1 WHERE id = 'rm-1'",
            rusqlite::params![
                serde_json::to_string(&[
                    AcEntry {
                        id: "ac-1".to_owned(),
                        criterion: "路线图可创建".to_owned(),
                        address: None,
                        met: None,
                    },
                    AcEntry {
                        id: "ac-2".to_owned(),
                        criterion: "零承载判据".to_owned(),
                        address: None,
                        met: None,
                    },
                ])
                .expect("ac json")
            ],
        )
        .expect("roadmap ac_json");
}

#[test]
fn query_roadmap_achievement_derives_per_milestone() {
    let h = Harness::new();
    seed_roadmap_achievement_fixture(&h);

    let dto = h
        .service()
        .query_roadmap_achievement(KEY, "demo")
        .expect("achievement");
    assert!(!dto.completed, "任一里程碑未达成 → 未达成");
    assert_eq!(dto.per_milestone.len(), 2);
    let ms1 = &dto.per_milestone[0];
    assert_eq!(ms1.milestone_id, "ms-1");
    assert_eq!(ms1.seq, 1);
    assert_eq!(ms1.spec_count, 2);
    assert!(ms1.all_completed);
    let ms2 = &dto.per_milestone[1];
    assert_eq!(ms2.spec_count, 1);
    assert!(!ms2.all_completed);
    // 零承载 warn：ac-1 被 ms-ac-1 承载，ac-2 无承载。
    assert_eq!(
        dto.warns
            .iter()
            .map(|w| w.ac_id.as_str())
            .collect::<Vec<_>>(),
        ["ac-2"]
    );
    assert_eq!(dto.warns[0].criterion, "零承载判据");

    // 全部达成 → completed = true。
    seed_spec_status(&h.conn, "sp-3", SpecStatus::Completed, TS).expect("complete spec-c");
    let dto = h
        .service()
        .query_roadmap_achievement(KEY, "demo")
        .expect("achievement");
    assert!(dto.completed);
    assert!(dto.per_milestone.iter().all(|m| m.all_completed));

    // 零里程碑 roadmap：completed = false（milestones.length > 0 门）。
    h.repos()
        .roadmaps
        .insert_seed("rm-2", KEY, "empty", "空路线图", TS)
        .expect("seed empty roadmap");
    let dto = h
        .service()
        .query_roadmap_achievement(KEY, "empty")
        .expect("achievement");
    assert!(!dto.completed);
    assert_eq!(dto.per_milestone, Vec::new());

    // 未知 slug 拒。
    let err = h
        .service()
        .query_roadmap_achievement(KEY, "ghost")
        .expect_err("unknown slug");
    assert_eq!(err.code, SpecErrorCode::RoadmapUnknown);
}
