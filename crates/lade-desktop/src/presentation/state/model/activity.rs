//! The Agent Session's activity log, and the drafts and inputs addressed to it.

use lade_protocol::client::{DeliveryState, DraftState};
use lade_protocol::types::{ActivityRole, DeliveryMode};

use super::ids::{ActivityItemId, DraftId, InputId, ObjectiveId, SessionId, Timestamp};
use super::review::Reference;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityItem {
    pub item_id: ActivityItemId,
    pub seq: u64,
    pub role: ActivityRole,
    pub title: String,
    pub text: String,
    pub tool_name: Option<String>,
    pub is_error: bool,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub id: DraftId,
    pub objective_id: ObjectiveId,
    pub destination_session_id: SessionId,
    pub reference: Reference,
    pub body: String,
    pub revision: u64,
    pub state: DraftState,
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSummary {
    pub input_id: InputId,
    pub objective_id: ObjectiveId,
    pub mode: DeliveryMode,
    pub text_preview: String,
    pub accepted_at: Timestamp,
    pub delivery: DeliveryState,
    pub blocked_reason: Option<String>,
}
