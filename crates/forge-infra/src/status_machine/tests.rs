//! 状态机引擎单元测试：构建期校验、查询面与断言面，期望值对照参照实现。

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use super::{EdgeMeta, MachineConfig, MachineError, StateDef, StateEdge, StateMachine};

fn config(
    initial: &'static str,
    states: Vec<(&'static str, Vec<(&'static str, EdgeMeta)>)>,
) -> MachineConfig<&'static str> {
    let mut map: HashMap<&'static str, StateDef<&'static str>> = HashMap::new();
    for (name, targets) in states {
        let edges: Vec<StateEdge<&'static str>> = targets
            .into_iter()
            .map(|(to, meta)| StateEdge { to, meta })
            .collect();
        map.insert(name, StateDef { targets: edges });
    }
    MachineConfig {
        initial,
        states: map,
    }
}

fn human() -> EdgeMeta {
    EdgeMeta {
        human_only: true,
        note_required: false,
    }
}

fn note() -> EdgeMeta {
    EdgeMeta {
        human_only: false,
        note_required: true,
    }
}

#[test]
fn define_accepts_wellformed_edge_table() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("approved", EdgeMeta::plain())]),
            ("approved", vec![("done", human())]),
            ("done", vec![]),
        ],
    ))
    .expect("well-formed config");
    assert_eq!(m.initial(), "draft");
}

#[test]
fn define_rejects_dangling_target() {
    let err = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("ghost", EdgeMeta::plain())]),
            ("done", vec![]),
        ],
    ))
    .expect_err("dangling target must be rejected at build time");
    assert_eq!(
        err,
        MachineError::DanglingTarget {
            state: "\"draft\"".to_owned(),
            target: "\"ghost\"".to_owned()
        }
    );
}

#[test]
fn define_rejects_unknown_initial() {
    let err = StateMachine::define(config(
        "ghost",
        vec![
            ("draft", vec![("done", EdgeMeta::plain())]),
            ("done", vec![]),
        ],
    ))
    .expect_err("unknown initial must be rejected at build time");
    assert_eq!(err, MachineError::UnknownInitial("\"ghost\"".to_owned()));
}

#[test]
fn can_transition_follows_edge_table() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("approved", EdgeMeta::plain())]),
            ("approved", vec![]),
        ],
    ))
    .expect("well-formed config");
    assert!(m.can_transition("draft", "approved"));
    assert!(!m.can_transition("approved", "draft"));
    assert!(!m.can_transition("draft", "ghost"));
}

#[test]
fn terminal_source_fails_before_unknown_target() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("done", EdgeMeta::plain())]),
            ("done", vec![]),
        ],
    ))
    .expect("well-formed config");
    let err = m
        .assert_transition("done", "ghost")
        .expect_err("terminal source");
    assert_eq!(
        err,
        MachineError::IllegalTransition {
            from: "\"done\"".to_owned(),
            to: "\"ghost\"".to_owned(),
            reason: super::TransitionFailure::TerminalSource,
        }
    );
}

#[test]
fn assert_transition_reports_illegal_edge() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("approved", EdgeMeta::plain())]),
            ("approved", vec![("done", EdgeMeta::plain())]),
            ("done", vec![]),
        ],
    ))
    .expect("well-formed config");
    let err = m
        .assert_transition("draft", "done")
        .expect_err("illegal edge");
    assert_eq!(
        err,
        MachineError::IllegalTransition {
            from: "\"draft\"".to_owned(),
            to: "\"done\"".to_owned(),
            reason: super::TransitionFailure::IllegalEdge,
        }
    );
    let err = m
        .assert_transition("ghost", "draft")
        .expect_err("unknown source");
    assert_eq!(
        err,
        MachineError::IllegalTransition {
            from: "\"ghost\"".to_owned(),
            to: "\"draft\"".to_owned(),
            reason: super::TransitionFailure::UnknownTarget,
        }
    );
}

#[test]
fn edge_meta_exposes_guard_flags() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            ("draft", vec![("rejected", note()), ("approved", human())]),
            ("rejected", vec![]),
            ("approved", vec![]),
        ],
    ))
    .expect("well-formed config");
    assert_eq!(m.edge_meta("draft", "approved"), Some(human()));
    assert_eq!(m.edge_meta("draft", "rejected"), Some(note()));
    assert_eq!(m.edge_meta("draft", "done"), None);
}

#[test]
fn available_transitions_lists_declared_edges_in_order() {
    let m = StateMachine::define(config(
        "draft",
        vec![
            (
                "draft",
                vec![("rejected", note()), ("approved", EdgeMeta::plain())],
            ),
            ("rejected", vec![]),
            ("approved", vec![]),
        ],
    ))
    .expect("well-formed config");
    assert_eq!(
        m.available_transitions("draft"),
        vec![("rejected", note()), ("approved", EdgeMeta::plain())]
    );
    assert_eq!(
        m.available_transitions("done"),
        Vec::<(&'static str, EdgeMeta)>::new()
    );
}

#[test]
fn empty_config_is_valid_only_with_matching_initial() {
    let err = StateMachine::define(MachineConfig::<&'static str> {
        initial: "draft",
        states: HashMap::new(),
    })
    .expect_err("initial must be defined");
    assert!(matches!(err, MachineError::UnknownInitial(_)));
}
