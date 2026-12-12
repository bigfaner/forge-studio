use std::collections::HashMap;
use std::sync::LazyLock;

use forge_infra::status_machine::{EdgeMeta, MachineConfig, StateDef, StateEdge, StateMachine};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GoalStatus {
    Pending,
    InProgress,
    AutoReviewing,
    AwaitingConfirmation,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecStatus {
    Draft,
    AwaitingApproval,
    Approved,
    InProgress,
    AwaitingAcceptance,
    Completed,
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectiveStatus {
    Pending,
    InProgress,
    AwaitingAcceptance,
    Completed,
}

impl GoalStatus {
    pub const ALL: [GoalStatus; 5] = [
        Self::Pending,
        Self::InProgress,
        Self::AutoReviewing,
        Self::AwaitingConfirmation,
        Self::Completed,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "待开始",
            Self::InProgress => "进行中",
            Self::AutoReviewing => "自动复核中",
            Self::AwaitingConfirmation => "待确认",
            Self::Completed => "已完成",
        }
    }
}

impl SpecStatus {
    pub const ALL: [SpecStatus; 7] = [
        Self::Draft,
        Self::AwaitingApproval,
        Self::Approved,
        Self::InProgress,
        Self::AwaitingAcceptance,
        Self::Completed,
        Self::Discarded,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "草稿",
            Self::AwaitingApproval => "待评审",
            Self::Approved => "已批准",
            Self::InProgress => "实现中",
            Self::AwaitingAcceptance => "待验收",
            Self::Completed => "已完成",
            Self::Discarded => "已废弃",
        }
    }
}

impl ObjectiveStatus {
    pub const ALL: [ObjectiveStatus; 4] = [
        Self::Pending,
        Self::InProgress,
        Self::AwaitingAcceptance,
        Self::Completed,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "待开始",
            Self::InProgress => "进行中",
            Self::AwaitingAcceptance => "待验收",
            Self::Completed => "已完成",
        }
    }
}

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

fn edge<S>(to: S, meta: EdgeMeta) -> StateEdge<S> {
    StateEdge { to, meta }
}

#[expect(
    clippy::expect_used,
    reason = "静态边表在契约测试中逐边比对过，构建期校验不会失败"
)]
fn machine<S: Copy + Eq + std::hash::Hash + std::fmt::Debug>(
    initial: S,
    states: impl IntoIterator<Item = (S, Vec<StateEdge<S>>)>,
) -> StateMachine<S> {
    let config = MachineConfig {
        initial,
        states: states
            .into_iter()
            .map(|(state, targets)| (state, StateDef { targets }))
            .collect::<HashMap<_, _>>(),
    };
    StateMachine::define(config).expect("边表构建期校验失败")
}

pub static GOAL_MACHINE: LazyLock<StateMachine<GoalStatus>> = LazyLock::new(|| {
    machine(
        GoalStatus::Pending,
        [
            (
                GoalStatus::Pending,
                vec![edge(GoalStatus::InProgress, EdgeMeta::plain())],
            ),
            (
                GoalStatus::InProgress,
                vec![edge(GoalStatus::AutoReviewing, EdgeMeta::plain())],
            ),
            (
                GoalStatus::AutoReviewing,
                vec![
                    edge(GoalStatus::AwaitingConfirmation, EdgeMeta::plain()),
                    edge(GoalStatus::InProgress, EdgeMeta::plain()),
                ],
            ),
            (
                GoalStatus::AwaitingConfirmation,
                vec![
                    edge(GoalStatus::Completed, HUMAN_ONLY),
                    edge(GoalStatus::InProgress, NOTE_REQUIRED),
                ],
            ),
            (GoalStatus::Completed, vec![]),
        ],
    )
});

pub static SPEC_MACHINE: LazyLock<StateMachine<SpecStatus>> = LazyLock::new(|| {
    machine(
        SpecStatus::Draft,
        [
            (
                SpecStatus::Draft,
                vec![
                    edge(SpecStatus::AwaitingApproval, EdgeMeta::plain()),
                    edge(SpecStatus::Discarded, HUMAN_ONLY_NOTE_REQUIRED),
                ],
            ),
            (
                SpecStatus::AwaitingApproval,
                vec![
                    edge(SpecStatus::Approved, EdgeMeta::plain()),
                    edge(SpecStatus::Draft, NOTE_REQUIRED),
                    edge(SpecStatus::Discarded, HUMAN_ONLY_NOTE_REQUIRED),
                ],
            ),
            (
                SpecStatus::Approved,
                vec![
                    edge(SpecStatus::InProgress, EdgeMeta::plain()),
                    edge(SpecStatus::Discarded, HUMAN_ONLY_NOTE_REQUIRED),
                ],
            ),
            (
                SpecStatus::InProgress,
                vec![
                    edge(SpecStatus::AwaitingAcceptance, EdgeMeta::plain()),
                    edge(SpecStatus::Discarded, HUMAN_ONLY_NOTE_REQUIRED),
                ],
            ),
            (
                SpecStatus::AwaitingAcceptance,
                vec![
                    edge(SpecStatus::Completed, HUMAN_ONLY),
                    edge(SpecStatus::InProgress, NOTE_REQUIRED),
                    edge(SpecStatus::Discarded, HUMAN_ONLY_NOTE_REQUIRED),
                ],
            ),
            (SpecStatus::Completed, vec![]),
            (
                SpecStatus::Discarded,
                vec![edge(SpecStatus::Draft, HUMAN_ONLY_NOTE_REQUIRED)],
            ),
        ],
    )
});

// 里程碑与路线图当前边表同构，按实体分立实例以隔离后续演进。
pub static MILESTONE_MACHINE: LazyLock<StateMachine<ObjectiveStatus>> =
    LazyLock::new(|| machine(ObjectiveStatus::Pending, objective_states()));

pub static ROADMAP_MACHINE: LazyLock<StateMachine<ObjectiveStatus>> =
    LazyLock::new(|| machine(ObjectiveStatus::Pending, objective_states()));

fn objective_states() -> Vec<(ObjectiveStatus, Vec<StateEdge<ObjectiveStatus>>)> {
    vec![
        (
            ObjectiveStatus::Pending,
            vec![edge(ObjectiveStatus::InProgress, EdgeMeta::plain())],
        ),
        (
            ObjectiveStatus::InProgress,
            vec![edge(ObjectiveStatus::AwaitingAcceptance, EdgeMeta::plain())],
        ),
        (
            ObjectiveStatus::AwaitingAcceptance,
            vec![
                edge(ObjectiveStatus::Completed, HUMAN_ONLY),
                edge(ObjectiveStatus::InProgress, NOTE_REQUIRED),
            ],
        ),
        (ObjectiveStatus::Completed, vec![]),
    ]
}
