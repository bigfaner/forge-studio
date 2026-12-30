use std::path::Path;

use forge_dispatch::studio_read::{
    AcTaskRef, CheckpointMetrics, DocRef, Inspector, SpecDetailHead, SpecKpi,
};

use super::bugs::bug_status_pill;
use super::*;

fn reference(task_id: &str, artifacts: &[&str]) -> AcTaskRef {
    AcTaskRef {
        task_id: task_id.to_owned(),
        commit: Some("fx-commit".to_owned()),
        gate: Some("compile:1 fmt:1 lint:1 test:1".to_owned()),
        artifacts: artifacts.iter().map(|a| (*a).to_owned()).collect(),
        debt: None,
        evidence: None,
        settlement_seq: 1,
    }
}

fn task(id: &str, local_id: &str) -> TaskCard {
    TaskCard {
        id: id.to_owned(),
        slug: "sd".to_owned(),
        local_id: local_id.to_owned(),
        title: format!("任务 {local_id}"),
        status: "completed".to_owned(),
        expert: None,
        deps: Vec::new(),
        waiting_on_me: Vec::new(),
    }
}

fn card() -> SpecDetailCard {
    SpecDetailCard {
        head: SpecDetailHead {
            slug: "sd".to_owned(),
            title: "夹具".to_owned(),
            roadmap_slug: None,
            milestone_title: None,
            status: "in_progress".to_owned(),
            tiers: Vec::new(),
        },
        kpi: SpecKpi {
            tasks_total: 2,
            tasks_done: 2,
            in_progress: 0,
            blocked: 0,
            ac_met: 1,
            ac_total: 1,
        },
        goals: vec![GoalNode {
            id: "g1".to_owned(),
            title: "证据".to_owned(),
            acs: vec![AcEvidence {
                id: "a1".to_owned(),
                text: "判据".to_owned(),
                status: "met".to_owned(),
                tasks: vec![
                    reference("t1", &["evidence/run.log", "evidence/shot.png"]),
                    reference("t2", &["evidence/run.log", "evidence/other.log"]),
                ],
            }],
        }],
        standalone_evidence: Vec::new(),
        tasks: vec![task("t1", "sd-a"), task("t2", "sd-b")],
        bugs: Vec::new(),
        history: Vec::new(),
        inspector: Inspector {
            checkpoints: CheckpointMetrics {
                total: 0,
                completed: 0,
                snapshots: None,
            },
            docs: Vec::<DocRef>::new(),
        },
    }
}

#[test]
fn ac_ratio_text_shows_met_total_with_pct() {
    assert_eq!(ac_ratio_text(1, 1), "1/1 (100%)");
    assert_eq!(ac_ratio_text(1, 3), "1/3 (33%)");
    assert_eq!(ac_ratio_text(0, 0), "0/0", "total 0 无百分比");
}

#[test]
fn doc_tree_rows_walk_all_files_dirs_first_sorted() {
    let root = tempfile::tempdir().expect("临时规格目录");
    let dir = root.path();
    std::fs::create_dir_all(dir.join("design").join("nested")).expect("建子目录");
    std::fs::write(dir.join("spec.md"), "# spec").expect("写 spec.md");
    std::fs::write(dir.join("design").join("design.md"), "# design").expect("写 design.md");
    std::fs::write(dir.join("design").join("nested").join("a.txt"), "x").expect("写 a.txt");
    std::fs::write(dir.join("notes.txt"), "n").expect("写 notes.txt");
    let rows = doc_tree_rows(dir).expect("读取文档目录");
    let labels: Vec<(bool, String, usize)> = rows
        .iter()
        .map(|row| (row.is_dir, row.name.to_string(), row.depth()))
        .collect();
    assert_eq!(
        labels,
        vec![
            (true, "design".to_owned(), 0),
            (true, "nested".to_owned(), 1),
            (false, "a.txt".to_owned(), 2),
            (false, "design.md".to_owned(), 1),
            (false, "notes.txt".to_owned(), 0),
            (false, "spec.md".to_owned(), 0),
        ],
        "深度优先平铺：目录在前、同级按名称序、层级 = components 数 − 1"
    );
}

#[test]
fn doc_tree_rows_missing_or_empty_dir_yield_empty() {
    assert!(
        doc_tree_rows(Path::new("absent-spec-dir"))
            .expect("缺失目录视为空")
            .is_empty(),
        "规格目录缺失整盒为空"
    );
    let empty = tempfile::tempdir().expect("临时空目录");
    assert!(
        doc_tree_rows(empty.path()).expect("读取空目录").is_empty(),
        "空目录整盒为空"
    );
}

#[test]
fn doc_tree_rows_file_path_returns_error() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("not-a-dir");
    std::fs::write(&file, "x").expect("写普通文件");
    let err = doc_tree_rows(&file).expect_err("非目录读取应返回错误");
    assert_eq!(err.kind(), std::io::ErrorKind::NotADirectory);
}

#[test]
fn ac_status_maps_kernel_three_state_strings() {
    assert_eq!(AcStatus::of("met"), Some(AcStatus::Met));
    assert_eq!(AcStatus::of("unmet"), Some(AcStatus::Unmet));
    assert_eq!(AcStatus::of("no-task-data"), Some(AcStatus::NoTaskData));
    assert_eq!(AcStatus::of("other"), None);
    assert_eq!(AcStatus::of("met").map(AcStatus::dot), Some(DOT_GREEN));
    assert_eq!(AcStatus::of("unmet").map(AcStatus::dot), Some(DOT_AMBER));
    assert_eq!(
        AcStatus::of("no-task-data").map(AcStatus::dot),
        Some(DOT_NEUTRAL)
    );
}

#[test]
fn gate_pill_passes_only_when_all_recorded_gates_hold() {
    assert_eq!(
        gate_pill(Some("compile:1 fmt:1 lint:1 test:1")),
        Some((PillVariant::Green, "通过"))
    );
    assert_eq!(
        gate_pill(Some("compile:1 test:0")),
        Some((PillVariant::Red, "未通过"))
    );
    assert_eq!(gate_pill(None), None);
    assert_eq!(gate_pill(Some("")), None);
}

#[test]
fn evidence_sequence_unions_all_task_artifacts_in_order() {
    let sequence = evidence_sequence(&card(), 0, 0);
    assert_eq!(
        sequence,
        vec![
            "evidence/run.log".to_owned(),
            "evidence/shot.png".to_owned(),
            "evidence/other.log".to_owned(),
        ],
        "多任务产物并集保序去重"
    );
    assert!(evidence_sequence(&card(), 1, 0).is_empty(), "越界为空");
}

#[test]
fn evidence_chips_order_images_then_logs_then_source() {
    let mixed = [
        "src/main.rs".to_owned(),
        "evidence/run.log".to_owned(),
        "evidence/shot.png".to_owned(),
        "design.md".to_owned(),
        "evidence/other.png".to_owned(),
    ];
    let ordered = evidence::ordered_artifacts(&mixed);
    assert_eq!(
        ordered,
        vec![
            "evidence/shot.png",
            "evidence/other.png",
            "evidence/run.log",
            "design.md",
            "src/main.rs",
        ],
        "chip 展示序 = 图片 → 日志/文档 → 源码，同组内保持读面原序（d87e4af5）"
    );
}

#[test]
fn evidence_doc_files_carry_ac_and_task_related_meta() {
    let (_, related) = evidence_doc_files(Path::new("."), &card(), 0, 0);
    assert_eq!(
        related,
        vec![
            SharedString::from("关联 AC AC-1.1"),
            SharedString::from("关联任务 sd-a、sd-b"),
        ],
        "元信息含关联 AC 与关联任务（任务 local_id 列表）"
    );
}

fn history_row_fixture(from: &str, to: &str) -> HistoryRow {
    HistoryRow {
        id: "t1".to_owned(),
        entity_kind: "spec".to_owned(),
        entity_id: "s1".to_owned(),
        title: "夹具".to_owned(),
        from_status: from.to_owned(),
        to_status: to.to_owned(),
        note: String::new(),
        actor: "plugin".to_owned(),
        created_at: "2026-01-01".to_owned(),
    }
}

#[test]
fn history_entries_map_status_pills_and_actor_time() {
    let entries = history_entries(&[
        history_row_fixture("draft", "awaiting_approval"),
        history_row_fixture("unknown", "in_progress"),
    ]);
    assert_eq!(entries.len(), 2);
    let HistoryLine::Transition { from, to } = &entries[0].line else {
        panic!("流转史应为 Transition 行");
    };
    assert_eq!(from.label, "草稿", "状态 pill 走词表中文");
    assert_eq!(from.variant, PillVariant::Gray);
    assert_eq!(to.label, "待评审", "状态 pill 走词表中文");
    assert_eq!(to.variant, PillVariant::Amber, "待评审琥珀");
    assert!(
        matches!(&entries[1].line, HistoryLine::Transition { from, .. } if from.variant == PillVariant::Gray && from.label == "未知状态"),
        "未知状态中性灰且不回显原值"
    );
    assert_eq!(entries[0].actor, "插件", "操作者走词表中文");
    assert_eq!(entries[0].time, "2026-01-01", "不可解析时间原文透传");
}

#[test]
fn history_entries_empty_note_collapses_to_none() {
    let mut noted = history_row_fixture("approved", "in_progress");
    noted.note = "复核说明".to_owned();
    let entries = history_entries(&[noted, history_row_fixture("draft", "awaiting_approval")]);
    assert_eq!(entries[0].note.as_deref(), Some("复核说明"));
    assert_eq!(entries[1].note, None, "空 note 不占位");
}

#[test]
fn bug_status_pill_follows_common_semantics() {
    assert_eq!(bug_status_pill("open"), ("待修复", PillVariant::Red));
    assert_eq!(bug_status_pill("fixed"), ("已修复", PillVariant::Green));
    assert_eq!(
        bug_status_pill("unresolved"),
        ("无法复现", PillVariant::Amber)
    );
    assert_eq!(bug_status_pill("closed"), ("已关闭", PillVariant::Gray));
}

#[test]
fn bug_card_renders_only_with_bugs_and_rows_carry_id_summary_meta() {
    let mut card = card();
    assert!(card.bugs.is_empty(), "夹具默认无 Bug");
    card.bugs.push(BugCard {
        id: "BUG-01".to_owned(),
        project_key: String::new(),
        summary: "夹具缺陷".to_owned(),
        bug_desc: String::new(),
        trigger_desc: String::new(),
        expected: String::new(),
        actual: String::new(),
        suspected: None,
        error_type: Some("ui-defect".to_owned()),
        bug_status: "open".to_owned(),
        commit_hash: None,
        worktree: None,
        branch: None,
        unresolved_reason: None,
        fix_approach: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
        source_task_id: Some("sd-a".to_owned()),
        recurrence_of: None,
        container_slug: Some("sd".to_owned()),
        report_session_id: None,
        fix_session_id: None,
        fixer: None,
        reporter: "agent".to_owned(),
        created_at: "2026-01-01".to_owned(),
        updated_at: "2026-01-01".to_owned(),
    });
    assert_eq!(card.bugs[0].id, "BUG-01");
    assert_eq!(bug_status_pill(&card.bugs[0].bug_status).0, "待修复");
}
