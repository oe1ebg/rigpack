//! Errors of the protocol layer. Every one names the step (the region name of the protocol: a framing, a step, a
//! block plan or an item) and, where it applies, a block address or a byte offset in the received stream.

use thiserror::Error;

/// Result of the protocol layer.
pub type Result<T> = std::result::Result<T, ProtoError>;

/// A problem found while building a protocol from its spec, a plan or a request, or while framing bytes. Problems of
/// a running machine are not errors: they end the run with a [`crate::Failure`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProtoError {
    /// `protocol.json` is unusable: it does not follow its schema, or a reference does not resolve.
    #[error("{step}: {message}")]
    Spec {
        /// The part of the protocol that is wrong.
        step: String,
        /// What is wrong.
        message: String,
    },
    /// A block range overlaps another or leaves the image.
    #[error("{step}: block at address {address:#06x}: {message}")]
    Plan {
        /// The plan part (`block_plan.read` or `block_plan.write`).
        step: String,
        /// Address of the offending block.
        address: u32,
        /// What is wrong.
        message: String,
    },
    /// A frame could not be cut from the byte stream.
    #[error("{step}: framing error at stream offset {offset}: {message}")]
    Framing {
        /// The framing key.
        step: String,
        /// Offset in the stream of the bytes pushed into the framer, where the bad frame starts.
        offset: u64,
        /// What is wrong.
        message: String,
    },
    /// The line went idle with an incomplete frame buffered (a padded framing, schema 0.3.6).
    #[error("{step}: framing error at stream offset {offset}: short frame: {message}")]
    ShortFrame {
        /// The framing key.
        step: String,
        /// Offset in the stream of the bytes pushed into the framer, where the short frame starts.
        offset: u64,
        /// What is wrong.
        message: String,
    },
    /// A frame of a fixed padded framing whose checksum verifies under neither coverage (schema 0.3.18).
    #[error("{step}: checksum error at stream offset {offset}: {message}")]
    Checksum {
        /// The framing key.
        step: String,
        /// Offset in the stream of the bytes pushed into the framer, where the bad frame starts.
        offset: u64,
        /// What is wrong.
        message: String,
    },
    /// A request names an item that the spec does not list.
    #[error("{step}: the spec has no item {key:?}")]
    UnknownItem {
        /// The sequence that was asked for.
        step: String,
        /// The key that was asked for.
        key: String,
    },
    /// A value could not be turned into the text of a set command.
    #[error("{step}: item {key:?}: {message}")]
    Value {
        /// The sequence that was asked for.
        step: String,
        /// The item.
        key: String,
        /// What is wrong.
        message: String,
    },
    /// A write image does not fit the plan, or the request is otherwise not for this machine.
    #[error("{step}: {message}")]
    Request {
        /// The sequence that was asked for.
        step: String,
        /// What is wrong.
        message: String,
    },
    /// The gate rules or the image policy of `protocol.json` are invalid, the pack type's refinements or resolvers
    /// do not fit them, or a session enables an undeclared opt-in. Names the entry (or opt-in, layout, part) id.
    #[error("{id}: {message}")]
    Rules {
        /// The entry id.
        id: String,
        /// What is wrong.
        message: String,
    },
    /// The image-level write policy refused the image.
    #[error("image policy: {0}")]
    Policy(#[from] crate::write_policy::PolicyRefusal),
}
