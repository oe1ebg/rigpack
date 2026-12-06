//! The optional `ble` object of `protocol.json` (schema 0.3.28, ADR 0037): a GATT link.
//!
//! One written characteristic value or one notification or indication is one packet. The object names the service, the
//! characteristic the host writes to, the characteristic that carries the replies, how each is used and the smallest
//! MTU the pack works with. The values are compile-time pack data: nothing at run time supplies or changes one.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced `ble`.
const SINCE: (u64, u64, u64) = (0, 3, 28);

/// How the host writes a characteristic value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BleWriteKind {
    /// The peer confirms every written value.
    WithResponse,
    /// The peer does not confirm.
    WithoutResponse,
}

/// How the radio's replies reach the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BleReplyKind {
    /// Notifications (not confirmed).
    Notify,
    /// Indications (confirmed by the host).
    Indicate,
}

/// The GATT link of a pack.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BleSettings {
    /// The service UUID.
    pub service: String,
    /// The characteristic the host writes to.
    pub write_characteristic: String,
    /// The characteristic that carries the replies.
    pub reply_characteristic: String,
    /// How a value is written.
    pub write_kind: BleWriteKind,
    /// How a reply arrives.
    pub reply_kind: BleReplyKind,
    /// The smallest negotiated MTU the pack works with (23 to 517).
    pub min_mtu: u16,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    ble: Option<BleSettings>,
}

fn spec_err(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "ble".to_string(),
        message,
    }
}

/// The `ble` settings of a `protocol.json` value. A dictionary without the object yields `None`; a dictionary below
/// 0.3.28 that has it is refused.
pub(crate) fn load(v: &Value) -> Result<Option<BleSettings>> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err(e.to_string()))?;
    let Some(b) = f.ble else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            "the section ble needs a schema_version of 0.3.28 or above".to_string(),
        ));
    }
    if b.write_characteristic
        .eq_ignore_ascii_case(&b.reply_characteristic)
    {
        return Err(spec_err(
            "the write and the reply characteristic must differ".to_string(),
        ));
    }
    Ok(Some(b))
}
