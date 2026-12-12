//! 四台机器边表契约测试：期望边集对照参照实现逐边转写，逐边比对（含元数据）。

use crate::machines::{
    GOAL_MACHINE, GoalStatus, MILESTONE_MACHINE, ObjectiveStatus, ROADMAP_MACHINE, SPEC_MACHINE,
    SpecStatus,
};
use forge_infra::status_machine::{EdgeMeta, StateMachine};

const PLAIN: EdgeMeta = EdgeMeta {
    human_only: false,
    note_required: false,
};
const HUMAN_ONLY: EdgeMeta = EdgeMeta {
    human_only: true,
    note_required: false,
};
const NOTE_REQUIRED: EdgeMeta = EdgeMeta {
    human_only: false,
    note_required: true,
};
const HUMAN_ONLY_NOTE_REQUIRED: EdgeMeta = EdgeMeta {
    human_only: true,
    note_required: true,
};

fn assert_edges<S>(initial: S, expected: &[(S, S, EdgeMeta)], machine: &StateMachine<S>)
where
    S: Copy + Eq + std::hash::Hash + std::fmt::Debug,
{
    assert_eq!(machine.initial(), initial, "初始状态不一致");

    let mut actual: Vec<(S, S, EdgeMeta)> = Vec::new();
    for (from, _, _) in expected {
        if actual.iter().any(|(seen_from, _, _)| seen_from == from) {
            continue;
        }
        for (to, meta) in machine.available_transitions(*from) {
            actual.push((*from, to, meta));
        }
    }
    assert_eq!(actual, expected, "边表逐边比对失败");

    for (from, to, meta) in expected {
        assert!(machine.can_transition(*from, *to), "期望边不合法");
        assert_eq!(machine.edge_meta(*from, *to), Some(*meta), "边元数据不一致");
    }
}

#[test]
fn goal_edges_match_reference() {
    let expected = vec![
        (GoalStatus::Pending, GoalStatus::InProgress, PLAIN),
        (GoalStatus::InProgress, GoalStatus::AutoReviewing, PLAIN),
        (
            GoalStatus::AutoReviewing,
            GoalStatus::AwaitingConfirmation,
            PLAIN,
        ),
        (GoalStatus::AutoReviewing, GoalStatus::InProgress, PLAIN),
        (
            GoalStatus::AwaitingConfirmation,
            GoalStatus::Completed,
            HUMAN_ONLY,
        ),
        (
            GoalStatus::AwaitingConfirmation,
            GoalStatus::InProgress,
            NOTE_REQUIRED,
        ),
    ];
    assert_edges(GoalStatus::Pending, &expected, &GOAL_MACHINE);
}

#[test]
fn spec_edges_match_reference() {
    let expected = vec![
        (SpecStatus::Draft, SpecStatus::AwaitingApproval, PLAIN),
        (
            SpecStatus::Draft,
            SpecStatus::Discarded,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
        (SpecStatus::AwaitingApproval, SpecStatus::Approved, PLAIN),
        (
            SpecStatus::AwaitingApproval,
            SpecStatus::Draft,
            NOTE_REQUIRED,
        ),
        (
            SpecStatus::AwaitingApproval,
            SpecStatus::Discarded,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
        (SpecStatus::Approved, SpecStatus::InProgress, PLAIN),
        (
            SpecStatus::Approved,
            SpecStatus::Discarded,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
        (
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
            PLAIN,
        ),
        (
            SpecStatus::InProgress,
            SpecStatus::Discarded,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
        (
            SpecStatus::AwaitingAcceptance,
            SpecStatus::Completed,
            HUMAN_ONLY,
        ),
        (
            SpecStatus::AwaitingAcceptance,
            SpecStatus::InProgress,
            NOTE_REQUIRED,
        ),
        (
            SpecStatus::AwaitingAcceptance,
            SpecStatus::Discarded,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
        (
            SpecStatus::Discarded,
            SpecStatus::Draft,
            HUMAN_ONLY_NOTE_REQUIRED,
        ),
    ];
    assert_edges(SpecStatus::Draft, &expected, &SPEC_MACHINE);
}

#[test]
fn milestone_edges_match_reference() {
    let expected = vec![
        (ObjectiveStatus::Pending, ObjectiveStatus::InProgress, PLAIN),
        (
            ObjectiveStatus::InProgress,
            ObjectiveStatus::AwaitingAcceptance,
            PLAIN,
        ),
        (
            ObjectiveStatus::AwaitingAcceptance,
            ObjectiveStatus::Completed,
            HUMAN_ONLY,
        ),
        (
            ObjectiveStatus::AwaitingAcceptance,
            ObjectiveStatus::InProgress,
            NOTE_REQUIRED,
        ),
    ];
    assert_edges(ObjectiveStatus::Pending, &expected, &MILESTONE_MACHINE);
}

#[test]
fn roadmap_edges_match_reference() {
    let expected = vec![
        (ObjectiveStatus::Pending, ObjectiveStatus::InProgress, PLAIN),
        (
            ObjectiveStatus::InProgress,
            ObjectiveStatus::AwaitingAcceptance,
            PLAIN,
        ),
        (
            ObjectiveStatus::AwaitingAcceptance,
            ObjectiveStatus::Completed,
            HUMAN_ONLY,
        ),
        (
            ObjectiveStatus::AwaitingAcceptance,
            ObjectiveStatus::InProgress,
            NOTE_REQUIRED,
        ),
    ];
    assert_edges(ObjectiveStatus::Pending, &expected, &ROADMAP_MACHINE);
}
