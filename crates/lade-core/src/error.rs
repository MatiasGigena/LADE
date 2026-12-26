use core::fmt;

use crate::domain::ids::DraftId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainError {
    StaleAssociation,
    StaleExecution,
    StaleReference { drafts: Vec<DraftId> },
    StaleCandidate,
    StaleTarget,
    InvalidLifecycle(&'static str),
    DurabilityFailure(&'static str),
    LimitReached(&'static str),
    NotFound(&'static str),
    InvalidRequest(&'static str),
    Conflict(&'static str),
    ExecutionUnavailable,
}

impl DomainError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::StaleAssociation => "stale_association",
            Self::StaleExecution => "stale_execution",
            Self::StaleReference { .. } => "stale_reference",
            Self::StaleCandidate => "stale_candidate",
            Self::StaleTarget => "stale_target",
            Self::InvalidLifecycle(_) => "invalid_lifecycle",
            Self::DurabilityFailure(_) => "durability_failure",
            Self::LimitReached(_) => "limit_reached",
            Self::NotFound(_) => "not_found",
            Self::InvalidRequest(_) => "invalid_request",
            Self::Conflict(_) => "conflict",
            Self::ExecutionUnavailable => "execution_unavailable",
        }
    }

    /// Human-readable reason, empty when the code says it all. Structured data such as the
    /// stale draft ids stays on the variant.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::StaleReference { drafts } => match drafts.len() {
                1 => "a feedback draft refers to code that changed".to_owned(),
                n => format!("{n} feedback drafts refer to code that changed"),
            },
            Self::NotFound(what) => format!("{what} not found"),
            Self::InvalidLifecycle(reason)
            | Self::DurabilityFailure(reason)
            | Self::LimitReached(reason)
            | Self::InvalidRequest(reason)
            | Self::Conflict(reason) => (*reason).to_owned(),
            _ => String::new(),
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.detail();
        if detail.is_empty() {
            formatter.write_str(self.code())
        } else {
            write!(formatter, "{}: {detail}", self.code())
        }
    }
}

impl core::error::Error for DomainError {}

#[cfg(test)]
mod tests {
    use super::DomainError;
    use crate::testing::draft_id;

    #[test]
    fn details_are_prose_and_never_repeat_codes_or_ids() {
        let error = DomainError::StaleReference {
            drafts: vec![draft_id(1), draft_id(2)],
        };
        assert_eq!(
            error.detail(),
            "2 feedback drafts refer to code that changed"
        );
        assert!(!error.detail().contains(&draft_id(1).to_string()));
        assert_eq!(DomainError::NotFound("draft").detail(), "draft not found");
        assert_eq!(DomainError::StaleTarget.detail(), "");
        assert_eq!(DomainError::StaleTarget.to_string(), "stale_target");
        assert_eq!(
            DomainError::Conflict("revision mismatch").to_string(),
            "conflict: revision mismatch"
        );
    }
}
