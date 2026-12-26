//! The view model the store holds: plain data converted from the service protocol, grouped by
//! what it describes. A protocol enum the desktop reads as it stands is re-exported; one that
//! needs methods, an order or other variants here has its own type.

mod activity;
mod ids;
mod objective;
mod review;
mod service;

pub use lade_protocol::client::{
    ApprovalState, CandidateStatus, ChangeStatus, DeliveryState, DiffLineKind, DraftState,
    ExecutionState, FileEncoding, NoticeLevel, SearchResultKind, SearchScope, Side,
    VerificationState,
};
pub use lade_protocol::types::{ActivityRole, DeliveryMode};

pub use activity::{ActivityItem, Draft, InputSummary};
pub use ids::{
    ActivityItemId, ApprovalId, ArtifactDigest, CandidateId, CaptureId, DraftId, GitId, InputId,
    ModelRef, ObjectiveId, RepoPath, SessionId, Timestamp, VerificationId, WorkspaceId,
};
pub use objective::{
    ActionAvailability, ActionName, ActionSurface, ApprovalSummary, Attention, AvailableAction,
    Badge, CandidateSummary, Execution, Intent, Lifecycle, ObjectiveDetail, ObjectiveSummary,
    Refusal, SessionInfo, TargetRef, TerminalOpenAction, VerificationSummary, Workspace,
};
pub use review::{
    Basis, ChangeList, ChangedFile, ContentNotice, DiffHunk, DiffLine, FileContent, FileDiff,
    FilePage, PageError, Reference, ReferenceVersion,
};
pub use service::{
    CommandsSave, ConnectionState, Load, NoticeScope, ReportCode, SearchResult, SearchResults,
    ServiceNotice, Settings,
};
