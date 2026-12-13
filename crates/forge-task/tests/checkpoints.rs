mod support;

use forge_task::checkpoints::{
    AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint,
};
use forge_task::errors::TaskError;
use support::{FixedClock, append_fixture_checkpoint, checkpoint_rows, fixed_clock, open_task_db};

fn input<'a>(
    project_key: &'a str,
    slug: &'a str,
    mark: CheckpointMark,
    wave_seq: Option<u32>,
) -> AppendCheckpointInput<'a> {
    AppendCheckpointInput {
        project_key,
        slug,
        mark,
        wave_seq,
        base_commit_hash: "abc1234",
        snapshots: CheckpointSnapshots {
            tasks_total: 3,
            commits_total: 12,
            fixes_total: 1,
            evidence_debts_total: 0,
        },
    }
}

#[test]
fn appends_one_row_and_roundtrips_all_columns() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();

    let checkpoint = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::Merged, None),
    )
    .expect("append checkpoint");

    assert_eq!(checkpoint.project_key, "p");
    assert_eq!(checkpoint.slug, "slug-a");
    assert_eq!(checkpoint.mark, CheckpointMark::Merged);
    assert_eq!(checkpoint.wave_seq, None);
    assert_eq!(checkpoint.base_commit_hash, "abc1234");
    assert_eq!(checkpoint.created_at, "2026-06-01T08:30:00.000Z");
    let snapshots = &checkpoint.snapshots;
    assert_eq!(snapshots.tasks_total, 3);
    assert_eq!(snapshots.commits_total, 12);
    assert_eq!(snapshots.fixes_total, 1);
    assert_eq!(snapshots.evidence_debts_total, 0);

    let rows = checkpoint_rows(&conn);
    assert_eq!(rows.len(), 1, "恰落一行");
}

#[test]
fn checkpoint_rows_are_append_only_via_triggers() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_fixture_checkpoint(&conn, &clock, "p", "slug-a", CheckpointMark::Stabilized);

    let update_err = conn
        .execute("UPDATE task_checkpoints SET mark = 'merged'", [])
        .map_err(TaskError::from)
        .expect_err("UPDATE 应被只追加触发器拒绝");
    assert_eq!(update_err.code(), "ERR_DB_ERROR");
    let delete_err = conn
        .execute("DELETE FROM task_checkpoints", [])
        .map_err(TaskError::from)
        .expect_err("DELETE 应被只追加触发器拒绝");
    assert_eq!(delete_err.code(), "ERR_DB_ERROR");

    let rows = checkpoint_rows(&conn);
    assert_eq!(rows.len(), 1, "原行未被篡改");
    assert_eq!(rows[0].mark, CheckpointMark::Stabilized);
}

#[test]
fn duplicate_milestone_checkpoint_is_rejected_with_zero_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_fixture_checkpoint(
        &conn,
        &clock,
        "p",
        "slug-a",
        CheckpointMark::FirstPassComplete,
    );

    let err = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::FirstPassComplete, None),
    )
    .expect_err("同一里程碑类重复登记应被拒");
    assert_eq!(err.code(), "ERR_CHECKPOINT_ALREADY_EXISTS");

    assert_eq!(checkpoint_rows(&conn).len(), 1, "拒绝零落库");
}

#[test]
fn milestone_uniqueness_scopes_to_project_container_mark() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_fixture_checkpoint(&conn, &clock, "p", "slug-a", CheckpointMark::RetroDone);

    append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-b", CheckpointMark::RetroDone, None),
    )
    .expect("不同容器同标记可登记");
    append_checkpoint(
        &conn,
        &clock,
        &input("q", "slug-a", CheckpointMark::RetroDone, None),
    )
    .expect("不同项目同容器同标记可登记");
    append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::Stabilized, None),
    )
    .expect("同容器不同标记可登记");

    assert_eq!(checkpoint_rows(&conn).len(), 4);
}

#[test]
fn derived_to_child_is_repeatable() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_fixture_checkpoint(&conn, &clock, "p", "slug-a", CheckpointMark::DerivedToChild);

    append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::DerivedToChild, None),
    )
    .expect("derived-to-child 不在唯一键内，可重复登记");
    append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::DerivedToChild, None),
    )
    .expect("derived-to-child 第三次登记");

    let rows = checkpoint_rows(&conn);
    assert_eq!(rows.len(), 3, "关系标记每次落新行");
    assert_eq!(rows[0].wave_seq, None, "关系标记不携带波次");
}

#[test]
fn review_wave_defaults_to_current_max_plus_one() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();

    let first = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, None),
    )
    .expect("first wave");
    let second = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, None),
    )
    .expect("second wave");

    assert_eq!(first.wave_seq, Some(1), "首波 = 1");
    assert_eq!(second.wave_seq, Some(2), "缺省取当前最大波次加一");
}

#[test]
fn review_wave_scopes_max_by_project_container() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, None),
    )
    .expect("wave 1 in p/slug-a");

    let other_container = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-b", CheckpointMark::ReviewWaveN, None),
    )
    .expect("wave in other container");
    assert_eq!(other_container.wave_seq, Some(1), "波次按容器圈定");
}

#[test]
fn explicit_review_wave_is_used_and_repeated_wave_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();

    let wave = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, Some(3)),
    )
    .expect("显式波次");
    assert_eq!(wave.wave_seq, Some(3), "调度域显式传入优先");

    let err = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, Some(3)),
    )
    .expect_err("同一波次重复落行应被拒");
    assert_eq!(err.code(), "ERR_CHECKPOINT_ALREADY_EXISTS");
    assert_eq!(checkpoint_rows(&conn).len(), 1);
}

#[test]
fn wave_seq_only_applies_to_review_wave() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();

    let err = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::Merged, Some(1)),
    )
    .expect_err("非 review-wave-N 标记不得携带波次");
    assert_eq!(err.code(), "ERR_CHECKPOINT_WAVE_SEQ_INVALID");
    assert_eq!(checkpoint_rows(&conn).len(), 0, "校验失败零落库");
}

#[test]
fn review_wave_must_be_at_least_one() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();

    let err = append_checkpoint(
        &conn,
        &clock,
        &input("p", "slug-a", CheckpointMark::ReviewWaveN, Some(0)),
    )
    .expect_err("波序数须 ≥1");
    assert_eq!(err.code(), "ERR_CHECKPOINT_WAVE_SEQ_INVALID");
    assert_eq!(checkpoint_rows(&conn).len(), 0, "校验失败零落库");
}

#[test]
fn listing_scopes_to_container_in_chronological_order() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("cp.db"));
    let clock = fixed_clock();
    append_fixture_checkpoint(
        &conn,
        &clock,
        "p",
        "slug-a",
        CheckpointMark::FirstPassComplete,
    );
    let later = FixedClock(clock.0 + chrono::Duration::seconds(60));
    append_fixture_checkpoint(&conn, &later, "p", "slug-a", CheckpointMark::Merged);
    append_fixture_checkpoint(&conn, &later, "p", "slug-b", CheckpointMark::Merged);

    let rows = forge_task::checkpoints::list_checkpoints(&conn, "p", "slug-a").expect("list");
    assert_eq!(rows.len(), 2, "不串容器");
    assert_eq!(rows[0].mark, CheckpointMark::FirstPassComplete);
    assert_eq!(rows[1].mark, CheckpointMark::Merged);
}
