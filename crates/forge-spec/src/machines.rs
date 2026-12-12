//! 四台状态机边表：逐边同参照实现，边表即唯一真源。

use std::collections::HashMap;
use std::sync::LazyLock;

use forge_infra::status_machine::{EdgeMeta, MachineConfig, StateDef, StateEdge, StateMachine};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Goal 终审状态机值域（五态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GoalStatus {
    /// 待开始。
    Pending,
    /// 进行中。
    InProgress,
    /// 自动复核中。
    AutoReviewing,
    /// 待确认。
    AwaitingConfirmation,
    /// 已完成。
    Completed,
}

/// Spec 状态机值域（七态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecStatus {
    /// 草稿。
    Draft,
    /// 待评审。
    AwaitingApproval,
    /// 已批准。
    Approved,
    /// 实现中。
    InProgress,
    /// 待验收。
    AwaitingAcceptance,
    /// 已完成。
    Completed,
    /// 已废弃。
    Discarded,
}

/// Objective（milestone/roadmap 共享）状态机值域（四态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObjectiveStatus {
    /// 待开始。
    Pending,
    /// 进行中。
    InProgress,
    /// 待验收。
    AwaitingAcceptance,
    /// 已完成。
    Completed,
}

impl GoalStatus {
    /// 值域封闭值表（DDL CHECK / schema 枚举同源）。
    pub const ALL: [GoalStatus; 5] = [
        Self::Pending,
        Self::InProgress,
        Self::AutoReviewing,
        Self::AwaitingConfirmation,
        Self::Completed,
    ];

    /// 中文状态名。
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
    /// 值域封闭值表（七态）。
    pub const ALL: [SpecStatus; 7] = [
        Self::Draft,
        Self::AwaitingApproval,
        Self::Approved,
        Self::InProgress,
        Self::AwaitingAcceptance,
        Self::Completed,
        Self::Discarded,
    ];

    /// 中文阶段名。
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
    /// 值域封闭值表（四态）。
    pub const ALL: [ObjectiveStatus; 4] = [
        Self::Pending,
        Self::InProgress,
        Self::AwaitingAcceptance,
        Self::Completed,
    ];

    /// 中文状态名。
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
    // 静态边表在契约测试中逐边比对过，构建期校验不会失败。
    StateMachine::define(config).expect("边表构建期校验失败")
}

/// Goal 终审状态机。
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

/// Spec 状态机。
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

/// 里程碑状态机（与路线图分开实例，当前边表同构）。
pub static MILESTONE_MACHINE: LazyLock<StateMachine<ObjectiveStatus>> =
    LazyLock::new(|| machine(ObjectiveStatus::Pending, objective_states()));

/// 路线图状态机（与里程碑分开实例，当前边表同构）。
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
