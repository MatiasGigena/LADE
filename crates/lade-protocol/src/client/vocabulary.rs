//! Closed wire vocabularies: error codes, safe actions, states, badges and action names.

use serde::{Deserialize, Serialize};

macro_rules! error_codes {
    ($($variant:ident = $code:literal,)*) => {
        /// Why a request was rejected; `as_str` is the wire code.
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
        pub enum ErrorCode { $(#[serde(rename = $code)] $variant),* }
        impl ErrorCode {
            #[cfg(test)]
            pub(crate) const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $code),* }
            }
        }
    };
}
error_codes! {
    Unauthorized = "unauthorized",
    StaleService = "stale_service",
    StaleAssociation = "stale_association",
    StaleExecution = "stale_execution",
    StaleReference = "stale_reference",
    StaleCandidate = "stale_candidate",
    StaleTarget = "stale_target",
    InvalidLifecycle = "invalid_lifecycle",
    UnsupportedContent = "unsupported_content",
    VersionMismatch = "version_mismatch",
    DurabilityFailure = "durability_failure",
    PermissionDenied = "permission_denied",
    LimitReached = "limit_reached",
    Interrupted = "interrupted",
    UnknownOperation = "unknown_operation",
    ReplayExpired = "replay_expired",
    DuplicateConflict = "duplicate_conflict",
    NotFound = "not_found",
    InvalidRequest = "invalid_request",
    Conflict = "conflict",
    ExecutionUnavailable = "execution_unavailable",
}
wire_enum!(SafeAction {
    Refresh,
    InspectPrevious,
    QueryOperation,
    RetryRead,
    ExplicitContinue,
    None,
});
wire_enum!(OperationState {
    Accepted,
    Pending,
    Completed,
    Blocked,
    Uncertain,
    Unknown,
});
wire_enum!(Side { Old, New });
wire_enum!(Lifecycle {
    Defined,
    Active,
    Frozen,
    Approved,
    Integrated,
    CompletedNoChanges,
    Discarded,
});
wire_enum!(ExecutionState {
    None,
    Starting,
    Running,
    Idle,
    Stopping,
    Cancelled,
    Failed,
});
wire_enum!(Attention {
    NeedsAttention,
    ReadyForReview,
    Working,
    Idle,
    Archived,
});
wire_enum!(Badge {
    Interrupted,
    DeliveryUncertain,
    StaleFeedback,
    VerificationFailed,
    VerificationMissing,
    IntegrationConflict,
    StaleTarget,
    LimitReached,
    CleanedUp,
    UnsentDrafts,
});
wire_enum!(CandidateStatus {
    Current,
    Historical,
    Invalidated,
});
wire_enum!(VerificationState {
    Running,
    Passed,
    Failed,
    Interrupted,
    Error,
});
wire_enum!(ApprovalState {
    Valid,
    Consumed,
    Invalidated,
});
wire_enum!(ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
});
wire_enum!(DraftState { Unsent, Submitted });
wire_enum!(DeliveryState {
    Queued,
    Dispatched,
    Received,
    Uncertain,
    Blocked,
});
wire_enum!(DiffLineKind { Context, Add, Del });
wire_enum!(SearchScope {
    Objectives,
    Files,
    Content,
});
wire_enum!(SearchResultKind {
    Objective,
    File,
    Content,
});
wire_enum!(FileEncoding { Utf8, Binary });
wire_enum!(TerminalMode {
    ReadWrite,
    ReadOnly
});
wire_enum!(TerminalCloseReason {
    Exited,
    Closed,
    ReviewFreeze,
    Lifecycle,
    Failed,
});
wire_enum!(StopReason { Exit, Logout });
wire_enum!(NoticeLevel {
    Info,
    Warning,
    Error,
});
wire_enum!(
    /// What a `service.notice` reports.
    NoticeCode {
        LeaseHeld,
        LinkOverflow,
        Recovery,
        ExecutionFailed,
        LimitReached,
        WorkerError,
        WorkerProtocolViolation,
        SessionCommandTimeout,
        CandidateInvalidated,
        StorageOk,
        StorageLow,
        StorageCritical,
    }
);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum ActionName {
    #[serde(rename = "objective.update_intent")]
    ObjectiveUpdateIntent,
    #[serde(rename = "execution.start")]
    ExecutionStart,
    #[serde(rename = "execution.cancel")]
    ExecutionCancel,
    #[serde(rename = "execution.resume")]
    ExecutionResume,
    #[serde(rename = "message.send")]
    MessageSend,
    #[serde(rename = "feedback.submit")]
    FeedbackSubmit,
    #[serde(rename = "review.freeze")]
    ReviewFreeze,
    #[serde(rename = "review.return")]
    ReviewReturn,
    #[serde(rename = "review.verify")]
    ReviewVerify,
    #[serde(rename = "review.approve")]
    ReviewApprove,
    #[serde(rename = "review.refresh")]
    ReviewRefresh,
    #[serde(rename = "review.integrate")]
    ReviewIntegrate,
    #[serde(rename = "objective.complete")]
    ObjectiveComplete,
    #[serde(rename = "objective.discard")]
    ObjectiveDiscard,
    #[serde(rename = "objective.cleanup")]
    ObjectiveCleanup,
    #[serde(rename = "objective.delete_history")]
    ObjectiveDeleteHistory,
    /// Opening a contained terminal: the reason says why not (no worktree yet, closed, no sandbox).
    #[serde(rename = "terminal.open")]
    TerminalOpen,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{
        ContentNoticeKind, Provenance, ProviderAuth, ProviderStatus, RequestName, ResourceKind,
        ResourceState,
    };
    use crate::schema::client_enum;
    use serde_json::Value;

    macro_rules! assert_closed {
        ($($name:ident => $pointer:literal),* $(,)?) => {$(
            assert_eq!(
                serde_json::to_value($name::ALL).expect("serialize"),
                client_enum($pointer),
                "{} differs from {}",
                stringify!($name),
                $pointer
            );
        )*};
    }

    #[test]
    fn every_closed_vocabulary_matches_the_contract_exactly() {
        assert_closed!(
            ErrorCode => "/$defs/ErrorCode",
            SafeAction => "/$defs/SafeAction",
            OperationState => "/$defs/OperationState",
            Side => "/$defs/Side",
            Lifecycle => "/$defs/Lifecycle",
            ExecutionState => "/$defs/ExecutionState",
            Attention => "/$defs/Attention",
            Badge => "/$defs/Badge",
            CandidateStatus => "/$defs/CandidateSummary/properties/status",
            VerificationState => "/$defs/VerificationSummary/properties/state",
            ApprovalState => "/$defs/ApprovalSummary/properties/state",
            ChangeStatus => "/$defs/ChangedFile/properties/status",
            DraftState => "/$defs/Draft/properties/state",
            DeliveryState => "/$defs/InputSummary/properties/delivery",
            DiffLineKind => "/$defs/DiffLine/properties/kind",
            SearchScope => "/$defs/SearchQuery/properties/scope",
            SearchResultKind => "/$defs/SearchResult/properties/kind",
            FileEncoding => "/$defs/FileContent/properties/encoding",
            TerminalMode => "/$defs/TerminalMode",
            TerminalCloseReason => "/$defs/TerminalClosed/properties/reason",
            StopReason => "/$defs/ServiceStopCommand/properties/reason",
            NoticeLevel => "/$defs/ServiceNotice/properties/level",
            NoticeCode => "/$defs/NoticeCode",
            ContentNoticeKind => "/$defs/ContentNotice/properties/kind",
            ProviderAuth => "/$defs/ProviderAuth",
            ProviderStatus => "/$defs/ProviderStatus",
            ResourceKind => "/$defs/ResourceKind",
            ResourceState => "/$defs/ResourceState",
        );
    }

    #[test]
    fn service_observed_is_the_only_provenance() {
        assert_eq!(Provenance::ALL, [Provenance::ServiceObserved]);
    }

    #[test]
    fn each_action_names_the_request_that_performs_it() {
        let Value::Array(actions) = client_enum("/$defs/ActionName") else {
            panic!("ActionName is a closed list")
        };
        for wire in actions {
            let action: ActionName = serde_json::from_value(wire.clone()).expect("known action");
            assert_eq!(serde_json::to_value(action).expect("serialize"), wire);
            assert!(
                wire.as_str().and_then(RequestName::parse).is_some(),
                "{wire}"
            );
        }
        assert!(serde_json::from_value::<ActionName>(Value::from("snapshot")).is_err());
    }
}
