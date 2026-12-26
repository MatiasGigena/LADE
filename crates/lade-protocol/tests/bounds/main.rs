//! Limits and failure modes at the protocol's edges: request correlation, frame size bounds and the
//! blocking transport.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code fails loudly on broken fixtures"
)]

mod frames;
mod requests;
mod transport;

use lade_protocol::types::Id;
use serde_json::{Value, json};

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn typed_id(n: usize) -> Id {
    Id::parse(id(n)).unwrap()
}
fn wire(body: Value) -> Vec<u8> {
    let mut envelope = json!({"protocol":1,"bundle":lade_protocol::BUNDLE});
    envelope["body"] = body;
    serde_json::to_vec(&envelope).unwrap()
}
