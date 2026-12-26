//! The client frame envelope and its body kinds.

use super::{EventFrame, Reply, RequestFrame};
use crate::types::{Capability, Id};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientEnvelope {
    pub protocol: u32,
    pub bundle: String,
    pub body: ClientBody,
}
impl ClientEnvelope {
    #[must_use]
    pub fn new(body: ClientBody) -> Self {
        Self {
            protocol: crate::VERSION,
            bundle: crate::BUNDLE.to_owned(),
            body,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ClientBody {
    #[serde(rename = "hello")]
    Hello,
    #[serde(rename = "auth")]
    Auth { capability: Capability },
    #[serde(rename = "welcome")]
    Welcome { service_epoch: Id, lease_id: Id },
    #[serde(rename = "request")]
    Request(RequestFrame),
    #[serde(rename = "reply")]
    Reply(Reply),
    #[serde(rename = "event")]
    Event(EventFrame),
}
