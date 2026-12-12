//! 通用状态机引擎：对状态类型泛型，构建期校验边表，不含任何具体状态类型。

use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use thiserror::Error;

#[cfg(test)]
mod tests;

/// 边元数据：完成确认边与驳回边两类守卫的数据源。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeMeta {
    /// 完成确认边（completed 入边）标记——终审动词单点守卫的数据源。
    pub human_only: bool,
    /// 驳回/退回边标记——note 必填守卫的数据源。
    pub note_required: bool,
}

impl EdgeMeta {
    /// 无元数据的普通边。
    #[must_use]
    pub const fn plain() -> Self {
        Self {
            human_only: false,
            note_required: false,
        }
    }
}

/// 逐边条目：目标状态 + 该边的元数据。
#[derive(Debug, Clone)]
pub struct StateEdge<S> {
    /// 目标状态。
    pub to: S,
    /// 该边的元数据。
    pub meta: EdgeMeta,
}

/// 状态定义：出边清单。
#[derive(Debug, Clone, Default)]
pub struct StateDef<S> {
    /// 可转变目标状态集合（声明式边表）。
    pub targets: Vec<StateEdge<S>>,
}

/// 工厂入参：初始状态 + 逐状态边表。
#[derive(Debug, Clone, Default)]
pub struct MachineConfig<S> {
    /// 初始状态。
    pub initial: S,
    /// 逐状态定义，判别键即状态值。
    pub states: HashMap<S, StateDef<S>>,
}

/// 断言失败的分类原因（与参照实现的三值一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionFailure {
    /// 目标状态未定义。
    UnknownTarget,
    /// 边表未声明该边。
    IllegalEdge,
    /// 源状态是终态（无出边）。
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

/// 构建期校验与断言流转的错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MachineError {
    /// 边表引用了未定义的状态。
    #[error(
        "status-machine: dangling target `{target:?}` in state `{state:?}` (state not defined)"
    )]
    DanglingTarget {
        /// 悬空引用所在的状态。
        state: String,
        /// 未定义的目标状态。
        target: String,
    },
    /// 初始状态未在边表中定义。
    #[error("status-machine: initial `{0:?}` is not a defined state")]
    UnknownInitial(String),
    /// 断言的流转不合法。
    #[error("status-machine: illegal transition `{from:?}` -> `{to:?}` ({reason})")]
    IllegalTransition {
        /// 流转的源状态。
        from: String,
        /// 流转的目标状态。
        to: String,
        /// 失败分类原因。
        reason: TransitionFailure,
    },
}

/// 通用状态机：一次定义，构建期 fail-fast 校验，运行时直查。
#[derive(Debug, Clone)]
pub struct StateMachine<S: Copy + Eq + Hash> {
    initial: S,
    edges: HashMap<S, Vec<(S, EdgeMeta)>>,
}

impl<S: Copy + Eq + Hash + Debug> StateMachine<S> {
    /// 定义状态机：构建期校验悬空引用与初始状态，非法即报错。
    ///
    /// # Errors
    /// 边表引用未定义的状态或初始状态未定义时返回 [`MachineError`]。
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

    /// 初始状态。
    #[must_use]
    pub const fn initial(&self) -> S {
        self.initial
    }

    /// 当前态是否可转到目标态。
    #[must_use]
    pub fn can_transition(&self, from: S, to: S) -> bool {
        self.check_edge(from, to).is_ok()
    }

    /// 守卫取元数据面：边存在则返回其元数据，边不存在返回 `None`。
    #[must_use]
    pub fn edge_meta(&self, from: S, to: S) -> Option<EdgeMeta> {
        self.edges
            .get(&from)?
            .iter()
            .find(|(target, _)| *target == to)
            .map(|(_, meta)| *meta)
    }

    /// 断言形态：流转不合法时返回带分类原因的错误。
    ///
    /// # Errors
    /// 终态作源、目标未定义或边表未声明该边时返回 [`MachineError::IllegalTransition`]。
    pub fn assert_transition(&self, from: S, to: S) -> Result<(), MachineError> {
        self.check_edge(from, to)
            .map_err(|reason| MachineError::IllegalTransition {
                from: format!("{from:?}"),
                to: format!("{to:?}"),
                reason,
            })
    }

    /// 当前态合法出口清单（目标 + 逐边元数据），按声明顺序。
    #[must_use]
    pub fn available_transitions(&self, from: S) -> Vec<(S, EdgeMeta)> {
        self.edges.get(&from).cloned().unwrap_or_default()
    }

    /// 显式失败原因：终态作源优先，其次目标未定义，最后非法边。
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
