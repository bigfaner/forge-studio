//! 任务状态机三张边表与动作表。
//!
//! 边表逐边照 dsh `plugins/task-loop/host/domain/tasks/state-machine.ts@91a4736d`
//! （agent / tool 两面）与 human 面规则（八态减自身）；本域未迁的循环动作只有边、没有动作。

use std::sync::LazyLock;

use forge_infra::status_machine::{EdgeMeta, MachineConfig, StateDef, StateEdge, StateMachine};

use crate::errors::TaskError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    Blocked,
    Suspended,
    Interrupted,
    Skipped,
    Rejected,
}

impl TaskStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Blocked => "blocked",
            Self::Suspended => "suspended",
            Self::Interrupted => "interrupted",
            Self::Skipped => "skipped",
            Self::Rejected => "rejected",
        }
    }

    #[must_use]
    pub const fn all() -> [Self; 8] {
        [
            Self::Pending,
            Self::InProgress,
            Self::Completed,
            Self::Blocked,
            Self::Suspended,
            Self::Interrupted,
            Self::Skipped,
            Self::Rejected,
        ]
    }

    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Skipped | Self::Rejected)
    }
}

pub(crate) fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAction {
    ClaimTask,
    SubmitTask,
    UnblockTask,
    ReleaseClaimedTask,
    ReviseAndRequeue,
    AutoBlock,
    AutoRestore,
    RejectLanding,
    ReviewTaskAc,
    TransitionTask,
}

impl TaskAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaimTask => "claimTask",
            Self::SubmitTask => "submitTask",
            Self::UnblockTask => "unblockTask",
            Self::ReleaseClaimedTask => "releaseClaimedTask",
            Self::ReviseAndRequeue => "reviseAndRequeue",
            Self::AutoBlock => "auto-block",
            Self::AutoRestore => "auto-restore",
            Self::RejectLanding => "rejectLanding",
            Self::ReviewTaskAc => "reviewTaskAc",
            Self::TransitionTask => "transition_task",
        }
    }
}

const fn edge(to: TaskStatus) -> StateEdge<TaskStatus> {
    StateEdge {
        to,
        meta: EdgeMeta::plain(),
    }
}

const fn note_required_edge(to: TaskStatus) -> StateEdge<TaskStatus> {
    StateEdge {
        to,
        meta: EdgeMeta {
            human_only: false,
            note_required: true,
        },
    }
}

fn program_config() -> MachineConfig<TaskStatus> {
    MachineConfig {
        initial: TaskStatus::Pending,
        states: [
            (
                TaskStatus::Pending,
                vec![edge(TaskStatus::InProgress), edge(TaskStatus::Blocked)],
            ),
            (
                TaskStatus::InProgress,
                vec![
                    edge(TaskStatus::Completed),
                    edge(TaskStatus::Blocked),
                    edge(TaskStatus::Interrupted),
                    edge(TaskStatus::Pending),
                    edge(TaskStatus::Suspended),
                ],
            ),
            (
                TaskStatus::Blocked,
                vec![
                    edge(TaskStatus::Completed),
                    edge(TaskStatus::InProgress),
                    edge(TaskStatus::Pending),
                ],
            ),
            (
                TaskStatus::Interrupted,
                vec![
                    edge(TaskStatus::InProgress),
                    edge(TaskStatus::Pending),
                    edge(TaskStatus::Blocked),
                ],
            ),
            (
                TaskStatus::Suspended,
                vec![edge(TaskStatus::Pending), edge(TaskStatus::Blocked)],
            ),
            (TaskStatus::Completed, vec![edge(TaskStatus::Interrupted)]),
            (TaskStatus::Skipped, vec![edge(TaskStatus::Interrupted)]),
            (TaskStatus::Rejected, vec![edge(TaskStatus::Interrupted)]),
        ]
        .into_iter()
        .map(|(state, targets)| (state, StateDef { targets }))
        .collect(),
    }
}

fn tool_config() -> MachineConfig<TaskStatus> {
    MachineConfig {
        initial: TaskStatus::Pending,
        states: [
            (
                TaskStatus::Pending,
                vec![
                    note_required_edge(TaskStatus::Suspended),
                    note_required_edge(TaskStatus::Blocked),
                    note_required_edge(TaskStatus::Skipped),
                    note_required_edge(TaskStatus::Rejected),
                ],
            ),
            (
                TaskStatus::InProgress,
                vec![
                    note_required_edge(TaskStatus::Suspended),
                    note_required_edge(TaskStatus::Interrupted),
                ],
            ),
            (
                TaskStatus::Blocked,
                vec![
                    note_required_edge(TaskStatus::Pending),
                    note_required_edge(TaskStatus::Skipped),
                    note_required_edge(TaskStatus::Rejected),
                ],
            ),
            (
                TaskStatus::Interrupted,
                vec![
                    note_required_edge(TaskStatus::Pending),
                    note_required_edge(TaskStatus::Suspended),
                    note_required_edge(TaskStatus::Skipped),
                    note_required_edge(TaskStatus::Rejected),
                ],
            ),
            (
                TaskStatus::Suspended,
                vec![
                    note_required_edge(TaskStatus::Pending),
                    note_required_edge(TaskStatus::Skipped),
                    note_required_edge(TaskStatus::Rejected),
                ],
            ),
            (TaskStatus::Completed, vec![]),
            (
                TaskStatus::Skipped,
                vec![
                    note_required_edge(TaskStatus::Pending),
                    note_required_edge(TaskStatus::Rejected),
                ],
            ),
            (
                TaskStatus::Rejected,
                vec![note_required_edge(TaskStatus::Pending)],
            ),
        ]
        .into_iter()
        .map(|(state, targets)| (state, StateDef { targets }))
        .collect(),
    }
}

fn human_config() -> MachineConfig<TaskStatus> {
    let mut states = std::collections::HashMap::new();
    for from in TaskStatus::all() {
        let targets = TaskStatus::all()
            .into_iter()
            .filter(|to| *to != from)
            .map(|to| StateEdge {
                to,
                meta: EdgeMeta {
                    human_only: true,
                    note_required: false,
                },
            })
            .collect();
        states.insert(from, StateDef { targets });
    }
    MachineConfig {
        initial: TaskStatus::Pending,
        states,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ActionEntry {
    pub from: TaskStatus,
    pub to: TaskStatus,
    pub actions: &'static [TaskAction],
}

/// 任务域自持的动作表：只含本 spec 与调度 spec 定义的写入点。
pub static ACTION_TABLE: &[ActionEntry] = &[
    entry(
        TaskStatus::Pending,
        TaskStatus::InProgress,
        &[TaskAction::ClaimTask],
    ),
    entry(
        TaskStatus::Pending,
        TaskStatus::Blocked,
        &[TaskAction::AutoBlock],
    ),
    entry(
        TaskStatus::InProgress,
        TaskStatus::Completed,
        &[TaskAction::SubmitTask],
    ),
    entry(
        TaskStatus::InProgress,
        TaskStatus::Blocked,
        &[TaskAction::SubmitTask],
    ),
    entry(
        TaskStatus::InProgress,
        TaskStatus::Pending,
        &[TaskAction::ReleaseClaimedTask, TaskAction::ReviseAndRequeue],
    ),
    entry(
        TaskStatus::Blocked,
        TaskStatus::Completed,
        &[TaskAction::SubmitTask],
    ),
    entry(
        TaskStatus::Blocked,
        TaskStatus::InProgress,
        &[TaskAction::ClaimTask],
    ),
    entry(
        TaskStatus::Blocked,
        TaskStatus::Pending,
        &[TaskAction::UnblockTask, TaskAction::AutoRestore],
    ),
    entry(
        TaskStatus::Interrupted,
        TaskStatus::InProgress,
        &[TaskAction::ClaimTask],
    ),
    entry(
        TaskStatus::Interrupted,
        TaskStatus::Pending,
        &[TaskAction::ReviseAndRequeue],
    ),
    entry(
        TaskStatus::Interrupted,
        TaskStatus::Blocked,
        &[TaskAction::AutoBlock],
    ),
    entry(
        TaskStatus::Suspended,
        TaskStatus::Blocked,
        &[TaskAction::AutoBlock],
    ),
    entry(
        TaskStatus::Completed,
        TaskStatus::Interrupted,
        &[TaskAction::RejectLanding, TaskAction::ReviewTaskAc],
    ),
    entry(
        TaskStatus::Skipped,
        TaskStatus::Interrupted,
        &[TaskAction::ReviewTaskAc],
    ),
    entry(
        TaskStatus::Rejected,
        TaskStatus::Interrupted,
        &[TaskAction::ReviewTaskAc],
    ),
];

const fn entry(from: TaskStatus, to: TaskStatus, actions: &'static [TaskAction]) -> ActionEntry {
    ActionEntry { from, to, actions }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("action table: `{from:?} -> {to:?}` does not hit the program-face edge table")]
pub struct ActionMissesEdge {
    pub from: TaskStatus,
    pub to: TaskStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssemblyError {
    #[error(transparent)]
    ActionMissesEdge(#[from] ActionMissesEdge),
    #[error(transparent)]
    Machine(#[from] forge_infra::status_machine::MachineError),
}

/// 三张边表与动作表的装配产物：调用方先过引擎校验边，再查动作表。
#[derive(Debug)]
pub struct Machines {
    program: StateMachine<TaskStatus>,
    tool: StateMachine<TaskStatus>,
    human: StateMachine<TaskStatus>,
}

impl Machines {
    pub fn assemble(action_table: &[ActionEntry]) -> Result<Self, AssemblyError> {
        let program = StateMachine::define(program_config())?;
        for item in action_table {
            if !program.can_transition(item.from, item.to) {
                return Err(ActionMissesEdge {
                    from: item.from,
                    to: item.to,
                }
                .into());
            }
        }
        Ok(Self {
            tool: StateMachine::define(tool_config())?,
            human: StateMachine::define(human_config())?,
            program,
        })
    }

    #[must_use]
    pub const fn program(&self) -> &StateMachine<TaskStatus> {
        &self.program
    }

    #[must_use]
    pub const fn tool(&self) -> &StateMachine<TaskStatus> {
        &self.tool
    }

    #[must_use]
    pub const fn human(&self) -> &StateMachine<TaskStatus> {
        &self.human
    }

    #[must_use]
    pub fn actions_on(&self, from: TaskStatus, to: TaskStatus) -> &'static [TaskAction] {
        ACTION_TABLE
            .iter()
            .find(|item| item.from == from && item.to == to)
            .map_or(&[], |item| item.actions)
    }

    #[must_use]
    pub fn is_action_allowed(&self, from: TaskStatus, to: TaskStatus, action: TaskAction) -> bool {
        self.actions_on(from, to).contains(&action)
    }
}

#[expect(
    clippy::expect_used,
    reason = "正本边表与动作表的一致性由契约测试逐边钉住，静态装配在此失败只可能是编程错误"
)]
pub static MACHINES: LazyLock<Machines> = LazyLock::new(|| {
    Machines::assemble(ACTION_TABLE).expect("built-in edge tables and action table are consistent")
});

#[must_use]
pub fn machines() -> &'static Machines {
    &MACHINES
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{Machines, TaskAction::*, TaskStatus::*, entry};

    #[test]
    fn parse_status_rejects_unknown_stored_value() {
        assert!(matches!(
            parse_status("weird"),
            Err(TaskError::InvalidStoredStatus(_))
        ));
    }

    // dsh agent 面边表正本：state-machine.ts 的 AGENT_STATES，钉住提交 91a4736d，
    // 对照 dsh ADR 2026-12-06-task-status-edge-metadata-agent-matrix 的逐边表转写。
    const PROGRAM_EDGES: &[(TaskStatus, TaskStatus)] = &[
        (Pending, InProgress),
        (Pending, Blocked),
        (InProgress, Completed),
        (InProgress, Blocked),
        (InProgress, Interrupted),
        (InProgress, Pending),
        (InProgress, Suspended),
        (Blocked, Completed),
        (Blocked, InProgress),
        (Blocked, Pending),
        (Interrupted, InProgress),
        (Interrupted, Pending),
        (Interrupted, Blocked),
        (Suspended, Pending),
        (Suspended, Blocked),
        (Completed, Interrupted),
        (Skipped, Interrupted),
        (Rejected, Interrupted),
    ];

    // dsh tool 面边表正本：同文件 TOOL_STATES，钉住提交 91a4736d。
    const TOOL_EDGES: &[(TaskStatus, TaskStatus)] = &[
        (Pending, Suspended),
        (Pending, Blocked),
        (Pending, Skipped),
        (Pending, Rejected),
        (InProgress, Suspended),
        (InProgress, Interrupted),
        (Blocked, Pending),
        (Blocked, Skipped),
        (Blocked, Rejected),
        (Interrupted, Pending),
        (Interrupted, Suspended),
        (Interrupted, Skipped),
        (Interrupted, Rejected),
        (Suspended, Pending),
        (Suspended, Skipped),
        (Suspended, Rejected),
        (Skipped, Pending),
        (Skipped, Rejected),
        (Rejected, Pending),
    ];

    // dsh 动作登记（Studio 域内写入点）：
    // 未迁循环动作 reconcileInterrupted / interruptedize / driver.pause /
    // onRecurrenceEscalation / restorePausedCards 只有边、没有动作。
    const ACTION_EXPECTATIONS: &[(TaskStatus, TaskStatus, &[TaskAction])] = &[
        (Pending, InProgress, &[ClaimTask]),
        (Pending, Blocked, &[AutoBlock]),
        (InProgress, Completed, &[SubmitTask]),
        (InProgress, Blocked, &[SubmitTask]),
        (InProgress, Pending, &[ReleaseClaimedTask, ReviseAndRequeue]),
        (Blocked, Completed, &[SubmitTask]),
        (Blocked, InProgress, &[ClaimTask]),
        (Blocked, Pending, &[UnblockTask, AutoRestore]),
        (Interrupted, InProgress, &[ClaimTask]),
        (Interrupted, Pending, &[ReviseAndRequeue]),
        (Interrupted, Blocked, &[AutoBlock]),
        (Suspended, Blocked, &[AutoBlock]),
        (Completed, Interrupted, &[RejectLanding, ReviewTaskAc]),
        (Skipped, Interrupted, &[ReviewTaskAc]),
        (Rejected, Interrupted, &[ReviewTaskAc]),
    ];

    fn expected_edges(machine: &StateMachine<TaskStatus>, expected: &[(TaskStatus, TaskStatus)]) {
        for from in TaskStatus::all() {
            let mut actual: Vec<_> = machine
                .available_transitions(from)
                .into_iter()
                .map(|(to, _)| (from, to))
                .collect();
            actual.sort();
            let mut want: Vec<_> = expected
                .iter()
                .copied()
                .filter(|(source, _)| *source == from)
                .collect();
            want.sort();
            assert_eq!(actual, want, "edge mismatch from `{}`", from.as_str());
        }
    }

    #[test]
    fn program_face_matches_dsh_edge_by_edge() {
        expected_edges(machines().program(), PROGRAM_EDGES);
    }

    #[test]
    fn tool_face_matches_dsh_edge_by_edge() {
        expected_edges(machines().tool(), TOOL_EDGES);
    }

    #[test]
    fn human_face_is_all_states_minus_self() {
        let machine = machines().human();
        for from in TaskStatus::all() {
            let mut actual: Vec<_> = machine
                .available_transitions(from)
                .into_iter()
                .map(|(to, _)| (from, to))
                .collect();
            actual.sort();
            let mut want: Vec<_> = TaskStatus::all()
                .into_iter()
                .filter(|to| *to != from)
                .map(|to| (from, to))
                .collect();
            want.sort();
            assert_eq!(actual, want, "human edges from `{}`", from.as_str());
            for (to, meta) in machine.available_transitions(from) {
                assert!(meta.human_only, "human edge `{to:?}` not human_only");
            }
        }
    }

    #[test]
    fn tool_face_edges_require_note_program_face_edges_are_plain() {
        let m = machines();
        for (from, to) in TOOL_EDGES {
            let meta = m.tool().edge_meta(*from, *to).expect("tool edge present");
            assert!(meta.note_required, "tool edge `{from:?}->{to:?}`");
        }
        for (from, to) in PROGRAM_EDGES {
            let meta = m
                .program()
                .edge_meta(*from, *to)
                .expect("program edge present");
            assert!(!meta.human_only && !meta.note_required);
        }
    }

    #[test]
    fn action_table_matches_dsh_registration() {
        let m = machines();
        for (from, to, actions) in ACTION_EXPECTATIONS {
            assert_eq!(
                m.actions_on(*from, *to),
                *actions,
                "actions on `{}` -> `{}`",
                from.as_str(),
                to.as_str()
            );
            for action in *actions {
                assert!(m.is_action_allowed(*from, *to, *action));
                assert!(m.program().can_transition(*from, *to));
            }
        }
        assert_eq!(ACTION_TABLE.len(), ACTION_EXPECTATIONS.len());
    }

    #[test]
    fn edges_without_migrated_actions_have_no_action() {
        let m = machines();
        for (from, to) in [
            (InProgress, Interrupted),
            (InProgress, Suspended),
            (Suspended, Pending),
        ] {
            assert!(
                m.program().can_transition(from, to),
                "edge `{}` -> `{}` must exist",
                from.as_str(),
                to.as_str()
            );
            let empty: &[TaskAction] = &[];
            assert_eq!(m.actions_on(from, to), empty);
        }
    }

    #[test]
    fn completed_has_no_outgoing_tool_transitions() {
        let m = machines();
        for to in TaskStatus::all() {
            assert!(
                !m.tool().can_transition(Completed, to),
                "completed -> `{}` must be rejected",
                to.as_str()
            );
        }
    }

    #[test]
    fn assembly_rejects_action_entry_missing_program_edge() {
        let bad = [entry(Pending, Completed, &[SubmitTask])];
        let err = Machines::assemble(&bad).expect_err("pending -> completed has no program edge");
        assert_eq!(
            err,
            AssemblyError::ActionMissesEdge(ActionMissesEdge {
                from: Pending,
                to: Completed,
            })
        );
    }

    #[test]
    fn assembly_accepts_only_entries_that_hit_program_edges() {
        let good: Vec<ActionEntry> = PROGRAM_EDGES
            .iter()
            .map(|(from, to)| entry(*from, *to, &[]))
            .collect();
        Machines::assemble(&good).expect("all program edges are legal assembly entries");
    }
}
