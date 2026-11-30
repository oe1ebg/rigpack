//! The model-access decision (SPEC G3, R10; schema 0.3.24, capability P43, ADR 0033 approval (c)).
//!
//! One pure function combines a model's verification status (from the pack's version dictionary), its two declared
//! allowances and the explicit per-run flag `allow_unverified` into allowed or a refusal:
//!
//! * read path: a read allowance of false is `model-read-not-allowed`; any other model is read, whatever its status,
//!   and the flag has no effect.
//! * write path: a write allowance of false is `model-write-not-allowed`, flag or not. A verified model passes. An
//!   unverified model passes only with the flag (`model-unverified` without it). An unknown model (one the pack's
//!   version dictionary does not list) is `model-unknown`, flag or not: the flag covers only known models.
//!
//! The flag never turns a forbidden allowance into an allowed one, and it never reaches a gate, the image policy, an
//! allowlist or a write set.

use rigpack_spec::ModelStatus;
use thiserror::Error;

use crate::model_access::ModelAccess;

/// The path a model is checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessPath {
    /// The image read.
    Read,
    /// A write (the image write, the restore's write step, the live set).
    Write,
}

/// Why the model access refused a run.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{code}: {message}")]
pub struct AccessRefusal {
    /// `model-read-not-allowed`, `model-write-not-allowed`, `model-unverified` or `model-unknown`.
    pub code: &'static str,
    /// The model code.
    pub model: String,
    /// The status word of the model ([`status_word`]).
    pub status: &'static str,
    /// The text of the refusal; it names the model code and the status word.
    pub message: String,
}

/// The status word of a verification status: `verified`, `unverified` or `unknown`.
pub fn status_word(status: ModelStatus) -> &'static str {
    match status {
        ModelStatus::Verified => "verified",
        ModelStatus::Unverified => "unverified",
        ModelStatus::Unknown => "unknown",
    }
}

/// The decision for `model` with `access` on `path`; `allow_unverified` is the explicit flag of this run.
pub fn decide(
    model: &str,
    access: ModelAccess,
    path: AccessPath,
    allow_unverified: bool,
) -> Result<(), AccessRefusal> {
    let status = status_word(access.status);
    let refuse = |code: &'static str, message: String| {
        Err(AccessRefusal {
            code,
            model: model.to_string(),
            status,
            message,
        })
    };
    match path {
        AccessPath::Read if !access.read => refuse(
            "model-read-not-allowed",
            format!("the pack does not allow the image read of the model {model} (status {status})"),
        ),
        AccessPath::Read => Ok(()),
        AccessPath::Write if !access.write => refuse(
            "model-write-not-allowed",
            format!(
                "the pack does not allow a write to the model {model} (status {status}), with or without \
                 allow-unverified"
            ),
        ),
        AccessPath::Write => match access.status {
            ModelStatus::Verified => Ok(()),
            ModelStatus::Unverified if allow_unverified => Ok(()),
            ModelStatus::Unverified => refuse(
                "model-unverified",
                format!(
                    "the model {model} is {status}: a write to it needs the explicit flag allow-unverified"
                ),
            ),
            ModelStatus::Unknown => refuse(
                "model-unknown",
                format!(
                    "the model {model} is {status} to the pack's model list: a write to it is refused, with or \
                     without allow-unverified"
                ),
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUSES: [ModelStatus; 3] = [
        ModelStatus::Verified,
        ModelStatus::Unverified,
        ModelStatus::Unknown,
    ];

    /// The outcome the rule states for one combination: `None` for allowed, or the refusal code.
    fn expected(
        status: ModelStatus,
        allowed: bool,
        path: AccessPath,
        flag: bool,
    ) -> Option<&'static str> {
        match (path, allowed, status, flag) {
            (AccessPath::Read, false, _, _) => Some("model-read-not-allowed"),
            (AccessPath::Read, true, _, _) => None,
            (AccessPath::Write, false, _, _) => Some("model-write-not-allowed"),
            (AccessPath::Write, true, ModelStatus::Verified, _) => None,
            (AccessPath::Write, true, ModelStatus::Unverified, true) => None,
            (AccessPath::Write, true, ModelStatus::Unverified, false) => Some("model-unverified"),
            (AccessPath::Write, true, ModelStatus::Unknown, _) => Some("model-unknown"),
        }
    }

    #[test]
    fn every_combination_of_status_allowance_path_and_flag_gets_the_stated_outcome() {
        let mut checked = 0;
        for status in STATUSES {
            for allowed in [true, false] {
                for path in [AccessPath::Read, AccessPath::Write] {
                    for flag in [true, false] {
                        // the allowance under test is the one of the path; the other one is allowed
                        let access = ModelAccess {
                            status,
                            read: allowed || path == AccessPath::Write,
                            write: allowed || path == AccessPath::Read,
                        };
                        let got = decide("TC1A", access, path, flag);
                        let want = expected(status, allowed, path, flag);
                        assert_eq!(got.as_ref().err().map(|r| r.code), want);
                        if let Err(r) = got {
                            assert_eq!(r.model, "TC1A");
                            assert_eq!(r.status, status_word(status));
                            assert!(r.message.contains("TC1A"));
                            assert!(r.message.contains(status_word(status)));
                            let text = r.to_string();
                            assert!(text.starts_with(r.code));
                        }
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 24);
    }

    #[test]
    fn the_flag_never_turns_a_forbidden_allowance_into_an_allowed_one() {
        for status in STATUSES {
            let none = ModelAccess {
                status,
                read: false,
                write: false,
            };
            for path in [AccessPath::Read, AccessPath::Write] {
                assert!(decide("TC1B", none, path, true).is_err());
            }
        }
    }

    #[test]
    fn an_unknown_model_is_read_when_its_read_is_allowed_and_never_written() {
        let unknown = ModelAccess {
            status: ModelStatus::Unknown,
            read: true,
            write: true,
        };
        assert_eq!(decide("TC1C", unknown, AccessPath::Read, false), Ok(()));
        for flag in [false, true] {
            let r = decide("TC1C", unknown, AccessPath::Write, flag).unwrap_err();
            assert_eq!((r.code, r.status), ("model-unknown", "unknown"));
        }
    }
}
