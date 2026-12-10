//! `rigpack-proto`: the protocol machines of rigpack (SPEC R8). Sans-IO: no sockets, no serial port, no
//! reading of a clock, no asynchronous runtime; the caller owns the transport and the timers and passes the time in.
//!
//! * [`machine`]: the [`Machine`] trait, `start(now)`, `feed(bytes, now)`, `tick(now)` and `disconnected()`, each
//!   returning an ordered list of [`Action`]s.
//! * [`framer`]: the terminator, length-prefixed and fixed-size framers the spec's `framing` entries choose.
//! * [`plan`]: `protocol.json` parsed once ([`Protocol`]): transport settings, framings, steps with their timeouts,
//!   sequences, the block plan and the live items.
//! * [`usb_settings`]: the optional `usb` object of `protocol.json` ([`UsbSettings`], schema 0.3.0; since 0.3.1 a pack may have it
//!   without a serial `transport`; since 0.3.3 it may declare a per-packet IN header).
//! * [`ble_settings`]: the optional `ble` object of `protocol.json` ([`BleSettings`], schema 0.3.28, ADR 0037): a GATT link.
//! * [`events`]: the optional `events` array (schema 0.3.28): unsolicited frames that the shared machine core sets aside.
//! * [`block_clone`]: the block-clone machine (a plan from the spec, hooks in code), with an optional rate change
//!   after `ident` and a probe run that sends only the ident (schema 0.3.2).
//! * [`growing_read`]: the growing read plan of `block_plan.read_growth` (schema 0.3.6): the total size comes from the
//!   first block, within declared limits. The framer of a padded answer (schema 0.3.6) is in [`framer`].
//! * [`link`]: the port rules and the flow control of `protocol.json` (schema 0.3.5), and the binding functions
//!   `classify_ports` and `link_settings` over them.
//! * [`radio_clone`]: the radio-started clone read (schema 0.3.10): the machine waits for the radio's first frame and
//!   acknowledges each data frame.
//! * [`generation`]: protocol generations chosen from the firmware, the minimum firmware and the variant query of the
//!   identify exchange (schema 0.3.11).
//! * [`generated`]: the values a write generates and lays into the image before the policy (schema 0.3.14, P33).
//! * [`request_write`]: the request-driven write, the slice helper and the machine shape (schema 0.3.15, P26).
//! * [`restore`]: the restore declarations, the item order and the restart wait (schema 0.3.17, P31).
//! * [`live_set`]: the live-set options, the temporary and the link items (schema 0.3.16, P30).
//! * [`readback`]: the read-back masks, commit-rewritten ranges, secret views and drift checks (schema 0.3.13, P32); [`readback_scope`]: the record-class scope, the verification read and the verify-pass marker (schema 0.3.29, ADR 0039).
//! * [`variant`]: the variant set, the soft model mismatch of a write (schema 0.3.12, ADR 0027).
//! * [`diagnostic_read`], [`prepared_read`], [`record_read`]: the diagnostic region read, the read sized by a prepare
//!   answer and the record read by id (schema 0.3.20, P40, P41, P46).
//! * [`live_memory`]: the live-memory machine (one command per item).
//!
//! # Actions and their order
//!
//! * [`Action::Configure`]: the serial settings of the spec; emitted once at the start, before the first `Send`, and
//!   only when the spec declares a serial transport (a pack with only a `usb` object has none, schema 0.3.1). A
//!   probe run ([`BlockClone::probe`]) emits none. After the first `Send` a `Configure` comes only directly after an
//!   accepted rate-change answer (schema 0.3.2): the spec's settings with the new rate, first in its batch, before the
//!   next `Send`.
//! * [`Action::Send`]: frame bytes. Every `Send` is followed in the same list by a [`Action::Wait`] whose deadline
//!   is `now` plus the step's timeout from the spec.
//! * [`Action::Progress`]: step, done, total; before the `Send` of the next step.
//! * [`Action::SaveBackup`]: the write run's full backup; before the first block-write `Send`.
//! * [`Action::Done`] / [`Action::Failed`]: exactly one of them ends a run; the machine returns nothing afterwards.
//!
//! # The gate and the write policy
//!
//! * [`gate`]: the only way from frame bytes to a [`GatedFrame`] (SPEC R9, ADR 0012), and from an inert
//!   [`VendorRequest`] to a [`GatedVendorRequest`] (schema 0.3.3, ADR 0015).
//!   Only the gate may turn frame bytes into transport values. Rules come only from a
//!   compiled-in pack type ([`GatePack`]); run-time inputs ([`Session`]) only narrow. The machines keep emitting plain
//!   bytes in [`Action::Send`]; [`Gate::gate_actions`] turns them into gated frames on the path of the run.
//! * [`write_policy`]: the image-level write policy. [`BlockClone::write`] takes only an [`ApprovedImage`], so a change
//!   outside the writable ranges is refused before any machine or frame exists.
//! * [`driver_pack`]: [`DriverPack`], what a pack supplies to the driver of `rigpack-io`: the identity of an image,
//!   the read and write machine factories (a write machine only from an [`ApprovedImage`]), the gate session and the
//!   regions of a layout.
//!
//! This crate defines no transport and writes to no device.

pub mod action;
pub mod bit_fields;
pub mod ble_settings;
pub mod block_clone;
pub mod compat;
pub mod credential;
pub mod device_info;
pub mod diagnostic_read;
pub mod driver_pack;
pub mod error;
pub mod events;
pub mod file_session;
pub mod fixed_padded;
pub mod framer;
pub mod gate;
pub mod generated;
pub mod generation;
pub mod growing_read;
pub mod link;
pub mod live_memory;
pub mod live_set;
pub mod machine;
pub mod mirror;
pub mod model_access;
pub mod operator_value;
pub mod plan;
pub mod prepared_read;
pub mod preserve;
pub mod purge;
pub mod radio_clone;
pub mod readback;
pub mod readback_scope;
pub mod record_read;
pub mod request_write;
pub mod restore;
pub mod subscriptions;
pub mod timing;
pub mod unlock;
pub mod usb_settings;
pub mod variant;
pub mod write_policy;

#[cfg(test)]
pub mod testkit;

pub use action::{
    Action, Failure, ItemResult, Millis, Outcome, Parity, Reason, Served, TransportSettings,
};
pub use bit_fields::{msb_bits, Forms};
pub use ble_settings::{BleReplyKind, BleSettings, BleWriteKind};
pub use block_clone::{BlockClone, BlockHooks};
pub use compat::{
    CompatKind, CompatOutcome, CompatPair, CompatResult, CompatSet, ModelPosition, PlannedCompat,
};
pub use credential::{CredentialMachine, SecretValue};
pub use device_info::{
    decode_entry, DeviceEntry, DeviceInfoDecl, EntryType, InfoValue, TextEncoding, UintOrder,
};
pub use diagnostic_read::{DiagnosticDecl, DiagnosticHooks, DiagnosticRead, DiagnosticRegion};
pub use driver_pack::{DriverPack, Identity, ReadMode};
pub use error::{ProtoError, Result};
pub use events::{
    decode_body, BodyBitOrder, BodyField, DecodedField, DecodedValue, Event, EventBody, EventDef,
};
pub use file_session::{ChunkAddress, FileDecl, FileEntry, FileHooks, FileName, FileSession};
pub use fixed_padded::{Coverage, FixedPadded, FixedPaddedDef, PaddedChecksum, PaddedFrame};
pub use framer::{
    framer_for, FixedFramer, FixedPaddedFramer, Framer, LengthFramer, PaddedFramer,
    TerminatorFramer,
};
pub use gate::{
    Explanation, FieldValue, FrameView, Gate, GatePack, GatePath, GatedAction, GatedFrame,
    GatedVendorRequest, Refinement, Refusal, Session, VendorData, VendorDirection, VendorRequest,
};
pub use generated::{
    fixed_host_bytes, Encoding, Generated, GeneratedEntry, GeneratedKind, GeneratedSet,
    GeneratedValues, HostValue, LocalTime, Snapshot, SourceError,
};
pub use generation::{
    standing, Choice, Generation, Generations, Identify, IdentifyHooks, Standing, VariantQuery,
    VariantReply,
};
pub use growing_read::GrownPlan;
pub use link::{classify_ports, link_settings, FlowControl, LinkPack, PortClass, PortRule};
pub use live_memory::{ItemHooks, LiveMemory};
pub use live_set::{LinkItem, LiveSetOptions, LiveSetSet};
pub use machine::{AnswerError, LeaveFrame, Machine, Mode, StepFrame, SubscriptionFrames};
pub use mirror::{mirror_target, Mirror, MirrorError, MirrorTarget};
pub use model_access::{ModelAccess, ModelAccessSet};
pub use operator_value::{OperatorRefusal, OperatorSlot, OperatorSlotSet, OperatorValues};
pub use plan::{
    Block, BlockPlan, FramingDef, FramingKind, ItemDef, Padding, Protocol, RateChange, RateSearch,
    ReadGrowth, SequenceKind, RATE_CHANGE_STEP,
};
pub use prepared_read::{PreparedDecl, PreparedHooks, PreparedRead};
pub use preserve::{
    AppliedPart, KindParts, Marker, MarkerSource, OwnedMerge, OwnedRange, OwnedSet, PartKind,
    PlannedPreserve, PreserveRecord, RadioOwned, WriteKind,
};
pub use purge::{PurgeDecl, ResetDecl};
pub use radio_clone::{RadioStarted, RadioStartedDecl, RadioStartedHooks};
pub use readback::{
    DriftCheck, Mask, Readback, ReadbackSet, Rewritten, SecretView, Span, Tolerance, ToleranceKind,
};
pub use readback_scope::{
    Pass, PassScope, ScopedMask, ScopedRewritten, VerificationRead, VerifyPass,
};
pub use record_read::{RecordDecl, RecordDef, RecordHooks, RecordRead};
pub use request_write::{
    send_served, DataFrame, FrameDecl, Reply, Request, RequestServer, RequestWrite,
    RequestWriteSet, ServeRefusal, ZeroCount,
};
pub use restore::{Restore, RestoreSet};
pub use subscriptions::{Subscription, SubscriptionFrame, SubscriptionSet};
pub use timing::{BlockReadRetry, Repeat, RepeatedStart, RetryDecl, TimingDecl};
pub use unlock::{
    CredentialEntry, CredentialFrame, SecretEncoding, SecretSlot, UnlockEntry, UnlockPath,
    UnlockSet, UnlockStep,
};
pub use usb_settings::{Reenumeration, UsbLayout, UsbMatch, UsbSettings};
pub use variant::{PlannedVariant, VariantPair, VariantSet};
pub use write_policy::{ApprovedImage, ImagePolicy, PolicyRefusal, Resolver};

#[cfg(test)]
mod tests;

// the unit tests of the generated values sit in `tests/generated.rs`
#[cfg(test)]
#[path = "tests/generated.rs"]
mod generated_tests;

// the unit tests of the request-driven write sit in `tests/request_write.rs`
#[cfg(test)]
#[path = "tests/request_write.rs"]
mod request_write_tests;

// the unit tests of the live-set options and the tolerant live machines sit in `tests/live_set.rs`
#[cfg(test)]
#[path = "tests/live_set.rs"]
mod live_set_tests;

// the unit tests of the restore declarations sit in `tests/restore.rs`
#[cfg(test)]
#[path = "tests/restore.rs"]
mod restore_tests;
