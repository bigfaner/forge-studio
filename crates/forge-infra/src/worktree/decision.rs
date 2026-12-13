#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoHead {
    OnBranch(String),
    Detached { sha: String },
    Unborn,
}

#[derive(Debug)]
pub struct BranchFacts<'a> {
    pub branch: &'a str,
    pub local_exists: bool,
    pub local_checked_out_elsewhere: bool,
    pub explicit_from: Option<&'a str>,
    pub head: RepoHead,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchDecision {
    UseLocal,
    ProbeOrigin,
    TrackOrigin,
    NewFrom { source: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionReject {
    BranchCheckedOut,
    SourceMissing,
    Unborn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginOutcome {
    TrackOrigin,
    FallToLayer3,
}

pub fn decide_branch(facts: &BranchFacts<'_>) -> Result<BranchDecision, DecisionReject> {
    if facts.local_exists {
        return if facts.local_checked_out_elsewhere {
            Err(DecisionReject::BranchCheckedOut)
        } else {
            Ok(BranchDecision::UseLocal)
        };
    }
    if facts.explicit_from.is_none() && facts.head == RepoHead::Unborn {
        return Err(DecisionReject::Unborn);
    }
    Ok(BranchDecision::ProbeOrigin)
}

pub fn decide_after_fetch(
    origin_ref_exists: bool,
    fallback: BranchDecision,
) -> Result<BranchDecision, DecisionReject> {
    let outcome = if origin_ref_exists {
        OriginOutcome::TrackOrigin
    } else {
        OriginOutcome::FallToLayer3
    };
    Ok(match outcome {
        OriginOutcome::TrackOrigin => BranchDecision::TrackOrigin,
        OriginOutcome::FallToLayer3 => fallback,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(
        branch: &'a str,
        head: RepoHead,
        explicit_from: Option<&'a str>,
    ) -> BranchFacts<'a> {
        BranchFacts {
            branch,
            local_exists: false,
            local_checked_out_elsewhere: false,
            explicit_from,
            head,
        }
    }

    #[test]
    fn local_branch_free_is_used_directly() {
        let f = BranchFacts {
            branch: "feat",
            local_exists: true,
            local_checked_out_elsewhere: false,
            explicit_from: Some("base"),
            head: RepoHead::OnBranch("main".to_owned()),
        };
        assert_eq!(decide_branch(&f), Ok(BranchDecision::UseLocal));
    }

    #[test]
    fn local_branch_checked_out_elsewhere_is_rejected() {
        let f = BranchFacts {
            branch: "feat",
            local_exists: true,
            local_checked_out_elsewhere: true,
            explicit_from: None,
            head: RepoHead::OnBranch("main".to_owned()),
        };
        assert_eq!(decide_branch(&f), Err(DecisionReject::BranchCheckedOut));
    }

    #[test]
    fn local_absent_probes_origin_with_explicit_from() {
        assert_eq!(
            decide_branch(&facts(
                "feat",
                RepoHead::OnBranch("main".to_owned()),
                Some("base")
            )),
            Ok(BranchDecision::ProbeOrigin)
        );
    }

    #[test]
    fn local_absent_probes_origin_over_on_branch_head() {
        assert_eq!(
            decide_branch(&facts("feat", RepoHead::OnBranch("main".to_owned()), None)),
            Ok(BranchDecision::ProbeOrigin)
        );
    }

    #[test]
    fn local_absent_probes_origin_over_detached_head() {
        assert_eq!(
            decide_branch(&facts(
                "feat",
                RepoHead::Detached {
                    sha: "abc123".to_owned()
                },
                None
            )),
            Ok(BranchDecision::ProbeOrigin)
        );
    }

    #[test]
    fn unborn_head_without_explicit_from_is_rejected() {
        assert_eq!(
            decide_branch(&facts("feat", RepoHead::Unborn, None)),
            Err(DecisionReject::Unborn)
        );
    }

    #[test]
    fn explicit_from_overrides_unborn_head() {
        assert_eq!(
            decide_branch(&facts("feat", RepoHead::Unborn, Some("base"))),
            Ok(BranchDecision::ProbeOrigin)
        );
    }

    #[test]
    fn existing_origin_ref_tracks_origin() {
        assert_eq!(
            decide_after_fetch(
                true,
                BranchDecision::NewFrom {
                    source: "main".to_owned()
                }
            ),
            Ok(BranchDecision::TrackOrigin)
        );
    }

    #[test]
    fn missing_origin_ref_falls_back_to_detached_sha() {
        assert_eq!(
            decide_after_fetch(
                false,
                BranchDecision::NewFrom {
                    source: "abc123".to_owned()
                }
            ),
            Ok(BranchDecision::NewFrom {
                source: "abc123".to_owned()
            })
        );
    }

    #[test]
    fn missing_origin_ref_falls_back_to_explicit_source() {
        assert_eq!(
            decide_after_fetch(
                false,
                BranchDecision::NewFrom {
                    source: "base".to_owned()
                }
            ),
            Ok(BranchDecision::NewFrom {
                source: "base".to_owned()
            })
        );
    }
}
