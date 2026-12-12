use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use thiserror::Error;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeMeta {
    pub human_only: bool,
    pub note_required: bool,
}

impl EdgeMeta {
    #[must_use]
    pub const fn plain() -> Self {
        Self {
            human_only: false,
            note_required: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StateEdge<S> {
    pub to: S,
    pub meta: EdgeMeta,
}

#[derive(Debug, Clone, Default)]
pub struct StateDef<S> {
    pub targets: Vec<StateEdge<S>>,
}

#[derive(Debug, Clone, Default)]
pub struct MachineConfig<S> {
    pub initial: S,
    pub states: HashMap<S, StateDef<S>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionFailure {
    UnknownTarget,
    IllegalEdge,
    TerminalSource,
}

impl std::fmt::Display for TransitionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl TransitionFailure {
    const fn label(self) -> &'static str {
        match self {
            Self::UnknownTarget => "UNKNOWN_TARGET",
            Self::IllegalEdge => "ILLEGAL_EDGE",
            Self::TerminalSource => "TERMINAL_SOURCE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MachineError {
    #[error(
        "status-machine: dangling target `{target:?}` in state `{state:?}` (state not defined)"
    )]
    DanglingTarget { state: String, target: String },
    #[error("status-machine: initial `{0:?}` is not a defined state")]
    UnknownInitial(String),
    #[error("status-machine: illegal transition `{from:?}` -> `{to:?}` ({reason})")]
    IllegalTransition {
        from: String,
        to: String,
        reason: TransitionFailure,
    },
}

#[derive(Debug, Clone)]
pub struct StateMachine<S: Copy + Eq + Hash> {
    initial: S,
    edges: HashMap<S, Vec<(S, EdgeMeta)>>,
}

impl<S: Copy + Eq + Hash + Debug> StateMachine<S> {
    pub fn define(config: MachineConfig<S>) -> Result<Self, MachineError> {
        for (state, def) in &config.states {
            for edge in &def.targets {
                if !config.states.contains_key(&edge.to) {
                    return Err(MachineError::DanglingTarget {
                        state: format!("{state:?}"),
                        target: format!("{:?}", edge.to),
                    });
                }
            }
        }
        if !config.states.contains_key(&config.initial) {
            return Err(MachineError::UnknownInitial(format!(
                "{:?}",
                config.initial
            )));
        }
        let edges = config
            .states
            .into_iter()
            .map(|(state, def)| {
                (
                    state,
                    def.targets.into_iter().map(|e| (e.to, e.meta)).collect(),
                )
            })
            .collect();
        Ok(Self {
            initial: config.initial,
            edges,
        })
    }

    #[must_use]
    pub const fn initial(&self) -> S {
        self.initial
    }

    #[must_use]
    pub fn can_transition(&self, from: S, to: S) -> bool {
        self.check_edge(from, to).is_ok()
    }

    #[must_use]
    pub fn edge_meta(&self, from: S, to: S) -> Option<EdgeMeta> {
        self.edges
            .get(&from)?
            .iter()
            .find(|(target, _)| *target == to)
            .map(|(_, meta)| *meta)
    }

    pub fn assert_transition(&self, from: S, to: S) -> Result<(), MachineError> {
        self.check_edge(from, to)
            .map_err(|reason| MachineError::IllegalTransition {
                from: format!("{from:?}"),
                to: format!("{to:?}"),
                reason,
            })
    }

    #[must_use]
    pub fn available_transitions(&self, from: S) -> Vec<(S, EdgeMeta)> {
        self.edges.get(&from).cloned().unwrap_or_default()
    }

    // 失败优先级与参照实现对齐：终态作源优先于目标未定义。
    fn check_edge(&self, from: S, to: S) -> Result<(), TransitionFailure> {
        let targets = self
            .edges
            .get(&from)
            .ok_or(TransitionFailure::UnknownTarget)?;
        if targets.is_empty() {
            return Err(TransitionFailure::TerminalSource);
        }
        if !self.edges.contains_key(&to) {
            return Err(TransitionFailure::UnknownTarget);
        }
        if !targets.iter().any(|(target, _)| *target == to) {
            return Err(TransitionFailure::IllegalEdge);
        }
        Ok(())
    }
}
