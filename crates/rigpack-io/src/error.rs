//! The one error type of rigpack-io.

use thiserror::Error;

/// Result of the transport layer.
pub type Result<T> = std::result::Result<T, IoError>;

/// What went wrong on a transport, in a fake, or in a transcript.
#[derive(Debug, Error)]
pub enum IoError {
    /// Nothing arrived by the deadline.
    #[error("timeout: nothing arrived by the deadline")]
    Timeout,
    /// The radio or the port is gone. Every later call fails the same way.
    #[error("disconnected")]
    Disconnected,
    /// This transport does not support the control, or the control carries a value the transport refuses. The text
    /// names the control or the setting.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// A fake got a send that its script does not expect.
    #[error("unexpected frame at send {index}: expected {expected:?}, got {got:?}")]
    UnexpectedFrame {
        /// Index of the send (0 for the first).
        index: usize,
        /// The expected frame, hex (empty when the script expects no send here).
        expected: String,
        /// The frame that was sent, hex.
        got: String,
    },
    /// The operating system or a writer failed.
    #[error("{operation}: {source}")]
    Io {
        /// What was attempted (`open`, `read`, `write`, `capture`).
        operation: String,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A transcript, a capture or an injection is invalid.
    #[error("transcript event {event}: {message}")]
    Transcript {
        /// Index of the event (0 for a problem of the document as a whole).
        event: usize,
        /// What is wrong.
        message: String,
    },
}

impl IoError {
    pub(crate) fn transcript(event: usize, message: impl Into<String>) -> IoError {
        IoError::Transcript {
            event,
            message: message.into(),
        }
    }

    /// Map an operating-system error of `operation`: a broken or removed port is `Disconnected`.
    pub(crate) fn from_os(operation: &str, e: std::io::Error) -> IoError {
        use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, NotConnected};
        match e.kind() {
            BrokenPipe | NotConnected | ConnectionReset | ConnectionAborted => {
                IoError::Disconnected
            }
            _ => IoError::Io {
                operation: operation.to_string(),
                source: e,
            },
        }
    }
}
