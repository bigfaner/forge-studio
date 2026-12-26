//! studio_read 门面集成测试：trait 注入形态、与 typed 入参拒收语义（全走 crate 公开面）。
use forge_dispatch::studio_read::*;
use serde::Deserialize;

#[derive(Debug)]
struct StubReader;

impl StudioReader for StubReader {
    fn overview_summary(&self, _input: &OverviewInput) -> Result<OverviewSummary, ReadError> {
        Ok(OverviewSummary {
            pending_decisions: 1,
            awaiting_acceptance_specs: 0,
            active_specs: 0,
            ac_met: 2,
            ac_total: 3,
            open_bugs: 4,
            running_workers: 5,
            max_slots: 6,
        })
    }

    fn shell_status(&self, _input: &ShellStatusInput) -> Result<ShellStatus, ReadError> {
        Err(ReadError::InvalidField {
            on: ShellStatusInput::NAME,
            detail: "stub".into(),
        })
    }

    fn spec_cards(&self, _input: &SpecCardsInput) -> Result<SpecCardPage, ReadError> {
        Err(ReadError::InvalidField {
            on: SpecCardsInput::NAME,
            detail: "stub".into(),
        })
    }

    fn project_tree(&self, _input: &ProjectTreeInput) -> Result<ProjectTree, ReadError> {
        Err(ReadError::InvalidField {
            on: ProjectTreeInput::NAME,
            detail: "stub".into(),
        })
    }

    fn roadmap_xray(&self, _input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError> {
        Err(ReadError::InvalidField {
            on: RoadmapXrayInput::NAME,
            detail: "stub".into(),
        })
    }

    fn milestone_view(&self, _input: &MilestoneViewInput) -> Result<MilestoneView, ReadError> {
        Err(ReadError::InvalidField {
            on: MilestoneViewInput::NAME,
            detail: "stub".into(),
        })
    }

    fn spec_detail_card(&self, _input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError> {
        Err(ReadError::InvalidField {
            on: SpecDetailInput::NAME,
            detail: "stub".into(),
        })
    }

    fn task_detail_card(&self, _input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        Err(ReadError::InvalidField {
            on: TaskDetailCardInput::NAME,
            detail: "stub".into(),
        })
    }

    fn active_workers(&self, _input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError> {
        Err(ReadError::InvalidField {
            on: ProjectInput::NAME,
            detail: "stub".into(),
        })
    }

    fn worker_detail(&self, _input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError> {
        Err(ReadError::InvalidField {
            on: WorkerDetailInput::NAME,
            detail: "stub".into(),
        })
    }

    fn list_attempts(&self, _input: &AttemptPageInput) -> Result<AttemptPage, ReadError> {
        Err(ReadError::InvalidField {
            on: AttemptPageInput::NAME,
            detail: "stub".into(),
        })
    }

    fn bug_stats(&self, _input: &BugStatsInput) -> Result<BugStats, ReadError> {
        Err(ReadError::InvalidField {
            on: BugStatsInput::NAME,
            detail: "stub".into(),
        })
    }

    fn bug_list(&self, _input: &ListBugsInput) -> Result<BugListPage, ReadError> {
        Err(ReadError::InvalidField {
            on: ListBugsInput::NAME,
            detail: "stub".into(),
        })
    }

    fn bug_detail(&self, _input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        Err(ReadError::InvalidField {
            on: BugIdInput::NAME,
            detail: "stub".into(),
        })
    }
}

#[test]
fn trait_is_object_safe_and_injectable_via_constructor() {
    let reader: std::sync::Arc<dyn StudioReader> = std::sync::Arc::new(StubReader);
    let input = OverviewInput {
        project_key: "demo".into(),
    };
    let summary = reader.overview_summary(&input).unwrap();
    assert_eq!(summary.pending_decisions, 1);
}

#[test]
fn known_input_deserializes() {
    let input = parse_input::<SpecCardsInput>(
        r#"{"project_key":"demo","milestone_id":null,"offset":0,"limit":50}"#,
    )
    .unwrap();
    assert_eq!(input.project_key, "demo");
    assert_eq!(input.milestone_id, None);
    assert_eq!(input.limit, 50);
}

#[test]
fn unknown_field_is_typed_rejected() {
    let error = parse_input::<OverviewInput>(r#"{"project_key":"demo","page":1}"#).unwrap_err();
    assert_eq!(error.code(), "ERR_STUDIO_READ_UNKNOWN_FIELD");
    assert!(matches!(error, ReadError::UnknownField { on, .. } if on == "OverviewInput"));
}

#[test]
fn unknown_field_is_typed_rejected_on_every_input_shape() {
    let shell_json = r#"{"project_keys":["a"],"workers":1}"#;
    let roadmap_json = r#"{"roadmap_slug":"r","limit":1}"#;
    let worker_json = r#"{"session_id":"s","extra":null}"#;
    assert_eq!(
        parse_input::<ShellStatusInput>(shell_json)
            .unwrap_err()
            .code(),
        "ERR_STUDIO_READ_UNKNOWN_FIELD"
    );
    assert_eq!(
        parse_input::<RoadmapXrayInput>(roadmap_json)
            .unwrap_err()
            .code(),
        "ERR_STUDIO_READ_UNKNOWN_FIELD"
    );
    assert_eq!(
        parse_input::<WorkerDetailInput>(worker_json)
            .unwrap_err()
            .code(),
        "ERR_STUDIO_READ_UNKNOWN_FIELD"
    );
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnumProbe {
    stream: ProbeStream,
}

impl StudioReadInput for EnumProbe {
    const NAME: &'static str = "EnumProbe";
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProbeStream {
    Run,
    Attempt,
}

#[test]
fn invalid_enum_value_is_typed_rejected() {
    let error = parse_input::<EnumProbe>(r#"{"stream":"nope"}"#).unwrap_err();
    assert_eq!(error.code(), "ERR_STUDIO_READ_INVALID_ENUM");
}

#[test]
fn malformed_field_is_typed_rejected_not_swallowed() {
    let type_error =
        parse_input::<AttemptPageInput>(r#"{"project_key":"demo","offset":"x","limit":5}"#)
            .unwrap_err();
    assert_eq!(type_error.code(), "ERR_STUDIO_READ_INPUT_INVALID");

    let syntax_error = parse_input::<AttemptPageInput>(r#"{"project_key":"demo""#).unwrap_err();
    assert_eq!(syntax_error.code(), "ERR_STUDIO_READ_INPUT_INVALID");
}

#[test]
fn error_codes_branch_on_typed_variant_not_message() {
    let unknown = ReadError::UnknownField {
        on: "X",
        detail: String::new(),
    };
    let invalid_enum = ReadError::InvalidEnum {
        on: "X",
        detail: String::new(),
    };
    assert_ne!(unknown.code(), invalid_enum.code());
}
