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
    /// No USB device matched the declared vendor and product id after the bounded searches.
    #[error("device-not-found: no USB device {vendor_id:04x}:{product_id:04x} after {attempts} search(es)")]
    DeviceNotFound {
        /// The declared vendor id.
        vendor_id: u16,
        /// The declared product id.
        product_id: u16,
        /// The number of searches made.
        attempts: u32,
    },
    /// More than one USB device matched; nothing was opened.
    #[error("device-ambiguous: {count} USB devices match {vendor_id:04x}:{product_id:04x}; nothing was opened")]
    AmbiguousDevice {
        /// The declared vendor id.
        vendor_id: u16,
        /// The declared product id.
        product_id: u16,
        /// How many devices matched.
        count: usize,
    },
    /// The operating system holds the declared USB interface (another driver owns it): the session is refused before
    /// any frame. rigpack never detaches a driver.
    #[error("interface-held: USB interface {interface} is held by another driver; rigpack never detaches a driver, so nothing was opened")]
    InterfaceHeld {
        /// The declared interface number.
        interface: u8,
    },
    /// The operating system denied the user access to the USB device while it was opened or its interface claimed.
    /// Nothing was configured, claimed, reset or transferred.
    #[error("usb-permission-denied: {operation}: the operating system denied access to the USB device; the product must give the user access to the device (on Linux a device permission rule)")]
    UsbPermissionDenied {
        /// What was attempted (`open` or `claim interface`).
        operation: String,
    },
    /// The declared USB interface has no driver that the USB stack can use. rigpack never detaches or replaces a
    /// driver.
    #[error("usb-driver-missing: USB interface {interface} has no driver that the USB stack can use; the product must bind a usable driver (on Windows WinUSB) to that interface")]
    UsbDriverMissing {
        /// The declared interface number.
        interface: u8,
    },
    /// The native USB backend cannot carry out a device control on the running platform (a reset or a configuration
    /// on Windows, `docs/USB.md`). The opener refuses before its first search; an open transport refuses without a
    /// device call.
    #[error("usb-control-unsupported: the native USB backend cannot carry out the device control `{control}` on {platform}; nothing was opened or sent, and the product has to avoid this control on that platform (see docs/USB.md)")]
    UsbControlUnsupported {
        /// The control: `reset` or `set configuration`.
        control: &'static str,
        /// The platform, for example `Windows`.
        platform: &'static str,
    },
    /// The device does not match the pack's USB interface and endpoint table (`usb.layouts`, P51): a product id of the
    /// declared vendor id without a row, or a descriptor that differs from the row. Nothing was configured, claimed
    /// or transferred.
    #[error("usb-layout-mismatch: product id {product_id}: {detail}")]
    UsbLayoutMismatch {
        /// The product id of the device.
        product_id: u16,
        /// What did not match.
        detail: String,
    },
    /// A packet is shorter than the per-packet bridge header the pack declares (`usb.in_header_bytes`), but not empty.
    #[error("short-packet: a packet of {length} byte(s) is shorter than the {header}-byte bridge header")]
    ShortPacket {
        /// The length of the packet.
        length: usize,
        /// The declared header size.
        header: usize,
    },
    /// A transcript, a capture or an injection is invalid.
    #[error("transcript event {event}: {message}")]
    Transcript {
        /// Index of the event (0 for a problem of the document as a whole).
        event: usize,
        /// What is wrong.
        message: String,
    },
    /// A foreign capture is invalid (`capture_import`): `location` names the record or the line.
    #[error("capture {location}: {message}")]
    Capture {
        /// Where: `record N`, `line N` or a part of the document.
        location: String,
        /// What is wrong.
        message: String,
    },
    /// A pcapng file is malformed (`pcapng`): the byte offset of the faulty block and its name.
    #[error("pcapng at byte {offset}, {block}: {message}")]
    Pcapng {
        /// The start offset of the faulty block.
        offset: usize,
        /// The block or region name (`section header`, `interface description`, `enhanced packet`, `option`, ...).
        block: String,
        /// What is wrong.
        message: String,
    },
}

impl IoError {
    pub(crate) fn pcapng(
        offset: usize,
        block: impl Into<String>,
        message: impl Into<String>,
    ) -> IoError {
        IoError::Pcapng {
            offset,
            block: block.into(),
            message: message.into(),
        }
    }

    pub(crate) fn capture(location: impl Into<String>, message: impl Into<String>) -> IoError {
        IoError::Capture {
            location: location.into(),
            message: message.into(),
        }
    }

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

/// Why the driver refused or ended a write, a read or a session (SPEC R10, `docs/SAFETY.md`). Every variant has a stable code
/// ([`DriverError::code`]); a variant with an offset, a region, a step or an address names them.
#[derive(Debug, Error)]
pub enum DriverError {
    /// The pack cannot tell the model of the image.
    #[error("image-unknown: the pack cannot tell the model of the image")]
    ImageUnknown,
    /// The image does not have the size of its model's read plan.
    #[error("image-size-plan: the image has {image} bytes, the plan of model {model} has {plan}")]
    ImageSizePlan {
        /// The model of the image.
        model: String,
        /// The length of the image.
        image: usize,
        /// The size of the plan.
        plan: usize,
    },
    /// A live write without a usable backup folder (none given, missing, or one that accepts no file).
    #[error("backup-dir-missing: {}", backup_dir_text(.path))]
    BackupDirMissing {
        /// The path given, if any.
        path: Option<std::path::PathBuf>,
    },
    /// A machine ended its run with a failure.
    #[error("machine-failed: {session} session: {failure}")]
    MachineFailed {
        /// The session (`backup`, `write` or `read-back`).
        session: &'static str,
        /// The failure: reason, step, block address or item.
        failure: rigpack_proto::Failure,
    },
    /// The gate refused a frame; no frame of its batch was sent.
    #[error("gate-refused: on the {path} path: {refusal}")]
    GateRefused {
        /// The path of the session.
        path: rigpack_proto::GatePath,
        /// The refusal.
        refusal: rigpack_proto::Refusal,
    },
    /// The radio's backup is of another model.
    #[error("model-mismatch: the radio holds model {radio}, the image is for model {image}")]
    ModelMismatch {
        /// The model of the backup.
        radio: String,
        /// The model of the image.
        image: String,
    },
    /// An image's text at a model-string position the pack declares (schema 0.3.25, P45) differs from that image's
    /// identity model. `side` is `image` or `radio` (the radio's backup). The run ends before any write-path frame.
    #[error("model-string-mismatch: the {side} has the text {text:?} at offset {offset} (size {size}), but its model is {model}")]
    ModelStringMismatch {
        /// Whose image disagrees: `image` or `radio`.
        side: &'static str,
        /// The model of that image's identity.
        model: String,
        /// The offset of the declared position.
        offset: usize,
        /// The size of the declared position.
        size: usize,
        /// The text found there (lossy, trailing NUL and space bytes trimmed).
        text: String,
    },
    /// The declared conversion of a model pair (schema 0.3.25, P45) failed, or its result does not identify as the
    /// radio's identity or does not carry the radio's model string. The run ends before any write-path frame.
    #[error("model-conversion-failed: the conversion {conversion} from model {image} to model {radio} failed: {reason}")]
    ModelConversionFailed {
        /// The model of the radio.
        radio: String,
        /// The model of the image.
        image: String,
        /// The key of the conversion rule.
        conversion: String,
        /// Why it failed.
        reason: String,
    },
    /// The merge of the radio-owned parts (schema 0.3.26, P44, ADR 0033 approval (d)) refused: a part or a marker of the
    /// pack's declaration does not fit the image or the backup. `item` names the range, merge or marker. The run ends
    /// before the backup is saved and before any write-path frame.
    #[error("preserve-refused: {item}: {message}")]
    PreserveRefused {
        /// The range, merge or marker that is refused.
        item: String,
        /// What is wrong.
        message: String,
    },
    /// The run asked for the write kind `clone` (the explicit `clone` option, P44), but the pack declares no entry for
    /// it. Refused before any line opens, also in a dry run.
    #[error(
        "clone-not-declared: the pack declares no radio-owned parts for the write kind {kind}"
    )]
    CloneNotDeclared {
        /// The write kind that was asked for.
        kind: &'static str,
    },
    /// The image to be written differs from the radio's privileged backup inside a range of a secret view the pack
    /// declares (P48, ADR 0033 WP18), and the run has no `allow_secret_change`. The error names the view, the first
    /// differing range and the layout region, never a byte value. The run ends before the backup is saved and before
    /// any write-path frame.
    #[error("secret-differs: the image differs from the radio in the secret view {view} (range at offset {offset}, size {size}, region {region}); nothing was written")]
    SecretDiffers {
        /// The key of the secret view.
        view: String,
        /// The offset of the first differing range.
        offset: usize,
        /// The size of that range.
        size: usize,
        /// The name of the layout region at that offset (`image` when no region holds it).
        region: String,
    },
    /// A live write was given the digest of the plan the user confirmed (the expected plan, ADR 0044 S2), and the
    /// core's own plan for this run has another digest. The run ends before any line opens, before the backup is read
    /// and before any frame. The error names both digests, never an image byte.
    #[error("plan-differs: the plan of this live run (digest {actual}) differs from the confirmed plan (digest {expected}); nothing was sent")]
    PlanDiffers {
        /// The digest the caller confirmed.
        expected: String,
        /// The digest of the core's own plan for this run.
        actual: String,
    },
    /// The radio's model and the image's model form a pair the pack declares as variants of each other (schema
    /// 0.3.12, P34, ADR 0027), and the operator did not confirm that difference for this write.
    #[error("variant-confirmation-required: the radio holds model {radio}, the image is for model {image}; the models differ only in {}, and this write needs the explicit variant confirmation", fields.join(", "))]
    VariantConfirmationRequired {
        /// The model of the backup.
        radio: String,
        /// The model of the image.
        image: String,
        /// The variant fields the two models differ in.
        fields: Vec<String>,
    },
    /// The drift check (schema 0.3.13, P32) read different bytes before and after its command: the radio changed on
    /// its own. The run ends before any write-path frame.
    #[error("drift-detected: the radio's byte at offset {offset} was {before:#04x} before the drift check and {after:#04x} after it; nothing was written")]
    DriftDetected {
        /// The first differing image offset.
        offset: usize,
        /// The byte before the command.
        before: u8,
        /// The byte after the command.
        after: u8,
    },
    /// A model's verification status or its declared allowance refuses the run (schema 0.3.24, P43, ADR 0033 approval
    /// (c)): `model-unverified` (a write to a model that is listed but not verified, without the explicit flag),
    /// `model-unknown` (a write to a model the pack's version dictionary does not list, flag or not),
    /// `model-write-not-allowed` and `model-read-not-allowed` (the pack's declared allowance is false, flag or not). No
    /// write-path frame was sent.
    #[error("{code}: {message}")]
    ModelAccessRefused {
        /// The stable code of the refusal.
        code: &'static str,
        /// The model code.
        model: String,
        /// The status word of the model: `verified`, `unverified` or `unknown`.
        status: &'static str,
        /// The text of the refusal; it names the model code and the status word.
        message: String,
    },
    /// The radio's backup has another firmware.
    #[error("firmware-mismatch: the radio has firmware {radio}, the image firmware {image}")]
    FirmwareMismatch {
        /// The firmware of the backup.
        radio: String,
        /// The firmware of the image.
        image: String,
    },
    /// A known firmware is below the minimum the pack declares (schema 0.3.11), or a write's image firmware is not
    /// known while the pack declares a minimum. The driver refuses before any write-path frame.
    #[error("firmware-below-minimum: the firmware {firmware} is below the minimum {minimum}")]
    FirmwareBelowMinimum {
        /// The firmware found (`unknown` for a write image that names none).
        firmware: String,
        /// The minimum the pack declares.
        minimum: String,
    },
    /// The radio's backup has another size.
    #[error("size-mismatch: the radio's image has {radio} bytes, the image {image}")]
    SizeMismatch {
        /// The size of the backup (its length, or the size of its identity).
        radio: usize,
        /// The size of the image.
        image: usize,
    },
    /// The pack cannot tell the model of the radio's backup.
    #[error("backup-unknown: the pack cannot tell the model of the radio's backup")]
    BackupUnknown,
    /// A file of the backup's name exists with other content; it was not overwritten.
    #[error("backup-exists-different: {path} exists with other content")]
    BackupExistsDifferent {
        /// The file.
        path: std::path::PathBuf,
    },
    /// A file of the payload's or the plan's name exists with other content; it was not overwritten (P49).
    #[error("payload-exists-different: {path} exists with other content")]
    PayloadExistsDifferent {
        /// The file.
        path: std::path::PathBuf,
    },
    /// The image policy refused the image (it names the offset and the region).
    #[error("policy-refused: {0}")]
    PolicyRefused(rigpack_proto::PolicyRefusal),
    /// The backup a write machine holds is not the backup the driver saved.
    #[error(
        "backup-digest: the write session's backup has SHA-256 {got}, the saved backup {saved}"
    )]
    BackupDigest {
        /// The digest of the saved backup.
        saved: String,
        /// The digest of the write machine's backup.
        got: String,
    },
    /// The transport reported a disconnect during the write session; the driver ended it, whatever the write
    /// machine answered. Nothing is retried or sent again.
    #[error("write-disconnected: {failure}")]
    WriteDisconnected {
        /// The failure of the write machine (step and block address).
        failure: rigpack_proto::Failure,
    },
    /// After a disconnect on a read path (the backup or the read-back), the machine answered with frames instead
    /// of its failure. The driver sent none of them and ended the session.
    #[error("send-after-disconnect: the {session} session's machine answered a disconnect with {frames} frame(s); none was sent")]
    SendAfterDisconnect {
        /// The session (`backup` or `read-back`).
        session: &'static str,
        /// The frames the machine asked to send.
        frames: usize,
    },
    /// A frame of the write session announced a session bound above the bound in force, or a bound the pack's static
    /// session lacks. A bound only narrows: the driver ended the write session before that frame was sent.
    #[error(
        "announced-bound: a write frame announces {bound} = {announced}, above the bound in force ({})",
        .limit.map_or_else(|| "none: the session has no such bound".to_string(), |l| l.to_string())
    )]
    AnnouncedBound {
        /// The bound.
        bound: String,
        /// The value the frame announces.
        announced: u64,
        /// The bound in force (`None` when the static session lacks it).
        limit: Option<u64>,
    },
    /// The radio did not come back for the read-back.
    #[error("reconnect-exhausted: no connection after {attempts} attempts{}", last_failure(.last))]
    ReconnectExhausted {
        /// The attempts made.
        attempts: u32,
        /// The error of the last failed open attempt (`None` when no attempt was made).
        last: Option<IoError>,
    },
    /// The read-back differs from the approved image outside the volatile ranges.
    #[error("readback-mismatch: byte {offset:#06x} in {region}: expected {expected:#04x}, read {read:#04x}")]
    ReadbackMismatch {
        /// The offset of the first differing byte.
        offset: usize,
        /// The region that holds it.
        region: String,
        /// The approved byte.
        expected: u8,
        /// The byte read back.
        read: u8,
    },
    /// A live write needs a generated value (schema 0.3.14, P33) that the caller did not supply, or a caller value does
    /// not fit its declared size or encoding. Nothing was opened; a value is never truncated, and the message never
    /// carries it.
    #[error("generated-source-missing: {0}")]
    GeneratedSourceMissing(rigpack_proto::SourceError),
    /// A frame of a request-driven write (schema 0.3.15, P26) differs from the approved image, or the radio asked for a
    /// range outside the image: the driver's check before the gate refused it. Neither that frame nor any later frame
    /// was sent.
    #[error("served-bytes-differ: byte {offset:#06x} in {region}: {detail}")]
    ServedBytesDiffer {
        /// The offset of the first differing byte, or of the first byte of the request outside the image.
        offset: usize,
        /// The region that holds it (`image` for an offset outside every region of the pack).
        region: String,
        /// What differs: the payload, the address, the count, or the request itself.
        detail: String,
    },
    /// No candidate rate of the pack's rate search answered the probe: every candidate was tried, in order, with
    /// the declared attempts.
    #[error(
        "rate-not-found: no answer at the candidate rates {rates:?}, {attempts} probe(s) each"
    )]
    RateNotFound {
        /// The candidate rates, in the order they were tried.
        rates: Vec<u32>,
        /// The probes per candidate.
        attempts: u32,
    },
    /// The probe machine of a rate search emitted a `Configure`; the search ended before anything of that batch was
    /// performed (the search alone sets the line to each candidate).
    #[error("probe-configure: the probe machine emitted a Configure; nothing of its batch was performed")]
    ProbeConfigure,
    /// A machine emitted a `Configure` with a rate the pack does not declare (its `transport` rate, its `rate_search`
    /// candidates and its `rate_change` rate). The session ended while the batch was gated: nothing of that batch
    /// was sent or applied.
    #[error("configure-rate: a Configure sets the rate {rate}, the pack declares {declared:?}")]
    UndeclaredRate {
        /// The rate of the `Configure`.
        rate: u32,
        /// The declared rates, sorted (empty when the pack declares none).
        declared: Vec<u32>,
    },
    /// A live request has no key, or names a key twice (ADR 0017). Nothing was opened.
    #[error("live-keys: {0}")]
    LiveKeys(String),
    /// After a live set, a fresh read of the key gave another value than the one set.
    #[error("live-readback-mismatch: {key}: expected {expected}, read {read}")]
    LiveReadbackMismatch {
        /// The key of the item.
        key: String,
        /// The value that was set.
        expected: serde_json::Value,
        /// The value read back.
        read: serde_json::Value,
    },
    /// A live set names a link-changing item (schema 0.3.16, P30) whose declaration lacks the opt-in. Nothing was
    /// opened, also in a dry run.
    #[error("live-link-not-opted-in: the item {key:?} changes the link and the pack does not opt in to setting it")]
    LiveLinkNotOptedIn {
        /// The key of the link item.
        key: String,
    },
    /// A live set was interrupted by the caller (schema 0.3.16, P30): no further set or link frame was sent, and the
    /// temporary items this session had changed were restored and read back.
    #[error(
        "live-interrupted: the live set was interrupted; restored: {}",
        keys_of(restored)
    )]
    LiveInterrupted {
        /// The temporary items put back, with their values.
        restored: Vec<(String, serde_json::Value)>,
    },
    /// A restore at the end of a live set (schema 0.3.16, P30) was refused or failed: the items that were not put
    /// back, and the code of the error the run ended with before.
    #[error("live-restore-failed: not restored: {}; the run had ended with {original}", not_restored.join(", "))]
    LiveRestoreFailed {
        /// The temporary items that were not put back.
        not_restored: Vec<String>,
        /// The code of the original error (`live-interrupted` for an interrupt).
        original: String,
    },
    /// An error of a live set that ran restores (schema 0.3.16, P30): the original error, with the temporary items that
    /// were put back. Its code is the original's.
    #[error("{error}; restored: {}", keys_of(restored))]
    LiveRestored {
        /// The original error.
        error: Box<DriverError>,
        /// The temporary items put back, with their values.
        restored: Vec<(String, serde_json::Value)>,
    },
    /// A restore run was given a file whose state marker is not radio-read (schema 0.3.17, F25): a file made without
    /// a radio is no backup. Nothing was opened, also in a dry run.
    #[error("backup-not-radio-read: the file's state marker is {state}, not radio-read; only a file the radio was read into is accepted as a backup")]
    BackupNotRadioRead {
        /// The state the file names, as the pack tells it ("other").
        state: String,
    },
    /// A restore run has no declaration for the model, or the request names an item outside the declared order
    /// (schema 0.3.17, P31). Nothing was opened, also in a dry run.
    #[error("restore-not-declared: {0}")]
    RestoreNotDeclared(String),
    /// The operator values of a write do not fit the slots the pack declares for the identity (schema 0.3.27, P52):
    /// `operator-value-missing` (a required value is not supplied), `operator-value-invalid` (not a decimal unsigned
    /// integer, or outside the declared range) or `operator-value-unknown` (a key the identity does not declare).
    /// Nothing was opened.
    #[error("{code}: {message}")]
    OperatorValue {
        /// The stable code.
        code: &'static str,
        /// The slot key (or the unknown key).
        key: String,
        /// What is wrong, naming the slot, its type and its range.
        message: String,
    },
    /// A run needs the secret of an unlock entry and none was supplied (schema 0.3.33, ADR 0040 WP-A2). Nothing was
    /// opened, also in a dry run. The text names the slot and the declared range, never a value or a length.
    #[error("secret-missing: the secret {slot:?} is required for this radio ({min} to {max} bytes, {encoding})")]
    SecretMissing {
        /// The key of the secret slot.
        slot: String,
        /// The declared smallest length in encoded bytes.
        min: u64,
        /// The declared largest length in encoded bytes.
        max: u64,
        /// The declared encoding.
        encoding: &'static str,
    },
    /// The supplied secret has the wrong encoding or a length outside the declared range (schema 0.3.33). Nothing was
    /// opened. The text names the slot and the declared range, never a value or a length.
    #[error("secret-invalid: the secret {slot:?} does not fit the slot ({min} to {max} bytes, {encoding})")]
    SecretInvalid {
        /// The key of the secret slot.
        slot: String,
        /// The declared smallest length in encoded bytes.
        min: u64,
        /// The declared largest length in encoded bytes.
        max: u64,
        /// The declared encoding.
        encoding: &'static str,
    },
    /// The radio did not accept the unlock frame of a session (schema 0.3.33): the check refused the answer, no
    /// answer came in time or the link dropped. Exactly one unlock frame was sent; it is never retried.
    #[error("unlock-refused: the radio did not accept the unlock in the {session} session at the step {step}")]
    UnlockRefused {
        /// The driver's name of the session.
        session: String,
        /// The declared unlock step.
        step: String,
    },
    /// The radio did not accept the re-lock frame of a session (schema 0.3.33). The radio may be left unlocked. The
    /// re-lock is never retried. A failed re-lock before the write session opened stops the run there, so nothing
    /// further was written; a failed re-lock of the write session or a later one leaves the write done, verified and
    /// kept.
    #[error("relock-failed: the radio did not accept the re-lock in the {} at the step {step}; {}", relock_sessions(.sessions), relock_tail(*.written))]
    RelockFailed {
        /// The driver's name of the first session whose re-lock failed.
        session: String,
        /// The declared re-lock step of that session.
        step: String,
        /// Every session whose re-lock failed, in order; the first one is `session`.
        sessions: Vec<String>,
        /// A write was done and verified in the run (the write session opened before the run ended).
        written: bool,
    },
    /// A diagnostic region, a record id or a sub-selector that the pack does not declare, or a pack without that read
    /// (schema 0.3.20, P40 and P46). Nothing was opened.
    #[error("read-not-declared: {0}")]
    ReadNotDeclared(String),
    /// A delete or a write of a radio file was asked for (schema 0.3.23, P42). The file session is read-only: nothing
    /// was opened and nothing was sent.
    #[error(
        "file-change-refused: {action} of a radio file is refused; the file session is read-only"
    )]
    FileChangeRefused {
        /// The refused action (`delete` or `write`).
        action: String,
    },
    /// The output folder of a file export does not exist (schema 0.3.23, P42). Nothing was opened.
    #[error("export-dir-missing: the output folder {path:?} does not exist")]
    ExportDirMissing {
        /// The folder named by the caller.
        path: std::path::PathBuf,
    },
    /// A different file of the exported name is in the output folder; it is never overwritten (schema 0.3.23, P42).
    #[error("export-exists-different: {path} exists with other content")]
    ExportExistsDifferent {
        /// The existing file.
        path: std::path::PathBuf,
    },
    /// The name of a radio file is not a plain file name (schema 0.3.23, P42). Nothing was written.
    #[error("file-name-unsafe: the file name {name:?} is not a plain file name")]
    FileNameUnsafe {
        /// The name the radio reported.
        name: String,
    },
    /// The radio did not answer an identify probe within the declared limit after the image write (schema 0.3.17, P31).
    #[error("restore-restart-timeout: no answer within {limit_ms} ms after {probes} probes")]
    RestoreRestartTimeout {
        /// The declared limit of the wait.
        limit_ms: u64,
        /// The number of probes that were sent.
        probes: u32,
    },
    /// The caller interrupted a read or a write run through an interruptible entry (ADR 0033 WP14). Once the mode was
    /// entered, the declared leave frame was sent (see [`DriverError::Left`]); a write that was interrupted left the
    /// radio's image as it was.
    #[error("interrupted: the run was interrupted by the caller")]
    Interrupted,
    /// A session that had entered the radio's mode ended with `error` and the driver sent the declared leave frame once
    /// (ADR 0033 WP14). The code is the original error's; the leave outcome never changes it.
    #[error("{error}; leave: {leave}")]
    Left {
        /// The error the session ended with.
        error: Box<DriverError>,
        /// What became of the leave frame.
        leave: LeaveOutcome,
    },
    /// The pack could not build a machine, a gate or its image policy, or its id is not a lower-case dotted key.
    #[error("pack: {0}")]
    Pack(rigpack_proto::ProtoError),
    /// The transport failed (other than a disconnect, which ends the session with its own code).
    #[error("io: {0}")]
    Io(IoError),
    /// A payload or plan file could not be written or flushed (P49).
    #[error("payload-io: {path}: {source}")]
    PayloadIo {
        /// The file.
        path: std::path::PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A backup file could not be read or written.
    #[error("backup-io: {path}: {source}")]
    BackupIo {
        /// The file.
        path: std::path::PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
}

/// An unsolicited frame the radio sent during a session of an identify, read, write or restore run (ADR 0037). It is
/// information only: no gate, verdict, exit code or result code depends on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioEvent {
    /// The driver's name of the session it arrived in, as in the errors (`identify`, `read`, `backup`, ...).
    pub session: String,
    /// The id of the declared event.
    pub id: String,
    /// The arrival time on that session's link clock, in milliseconds.
    pub at_ms: u64,
    /// The complete frame.
    pub frame: Vec<u8>,
    /// Set instead of a frame when this entry is a [`SubscriptionWarning`] of the session core, which travels in the
    /// run's one side list so that every caller of the reports gets it; `id` then names the event and `frame` is empty.
    pub warning: Option<SubscriptionWarning>,
}

impl RadioEvent {
    /// The entry of a failed subscribe or cancel frame of `session`.
    pub fn warning(session: &str, event: &str, warning: SubscriptionWarning) -> RadioEvent {
        RadioEvent {
            session: session.to_string(),
            id: event.to_string(),
            at_ms: 0,
            frame: Vec::new(),
            warning: Some(warning),
        }
    }
}

/// Which frame of an event subscription failed (ADR 0040 WP-E2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionFrameKind {
    /// The frame that subscribes to the event, sent right after the mode was entered.
    Subscribe,
    /// The frame that cancels the subscription, sent before the leave frame.
    Cancel,
}

impl SubscriptionFrameKind {
    /// The stable name: `subscribe` or `cancel`.
    pub fn name(self) -> &'static str {
        match self {
            SubscriptionFrameKind::Subscribe => "subscribe",
            SubscriptionFrameKind::Cancel => "cancel",
        }
    }
}

/// What became of a subscribe or cancel frame that did not succeed. It is only a warning: the run keeps its result and
/// its code (ADR 0040).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionOutcome {
    /// The frame was sent and no accepted answer came in time.
    Unanswered,
    /// The radio refused the frame (an answer of the wrong form).
    Refused,
    /// The link failed the send.
    Unsent,
    /// The gate of the session's path refused the frame; nothing was sent.
    GateRefused,
}

impl SubscriptionOutcome {
    /// The stable name: `unanswered`, `refused`, `unsent` or `gate-refused`.
    pub fn name(self) -> &'static str {
        match self {
            SubscriptionOutcome::Unanswered => "unanswered",
            SubscriptionOutcome::Refused => "refused",
            SubscriptionOutcome::Unsent => "unsent",
            SubscriptionOutcome::GateRefused => "gate-refused",
        }
    }
}

/// A subscribe or cancel frame of a read run that did not succeed (schema 0.1.22). The session and the event id are
/// in the [`RadioEvent`] that carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionWarning {
    /// The frame that failed.
    pub frame: SubscriptionFrameKind,
    /// What became of it.
    pub outcome: SubscriptionOutcome,
}

/// What became of the leave frame that the driver sent after a session that had entered the radio's mode ended in an
/// error, an interrupt or a disconnect (ADR 0033 WP14). It is recorded and never changes the error's code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveOutcome {
    /// A frame that the pack's leave-answer check accepts arrived within the leave step's declared timeout.
    Answered,
    /// The frame was sent and no accepted answer came in time.
    Unanswered,
    /// The link failed the send (for example after a disconnect).
    Unsent,
    /// The gate of the session's path refused the leave frame; nothing was sent.
    Refused,
}

impl LeaveOutcome {
    /// Every outcome, in the order of the documentation.
    pub const ALL: [LeaveOutcome; 4] = [
        LeaveOutcome::Answered,
        LeaveOutcome::Unanswered,
        LeaveOutcome::Unsent,
        LeaveOutcome::Refused,
    ];

    /// The stable name: `answered`, `unanswered`, `unsent` or `refused`.
    pub fn name(self) -> &'static str {
        match self {
            LeaveOutcome::Answered => "answered",
            LeaveOutcome::Unanswered => "unanswered",
            LeaveOutcome::Unsent => "unsent",
            LeaveOutcome::Refused => "refused",
        }
    }
}

impl std::fmt::Display for LeaveOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The text of `backup-dir-missing`: it names the folder, or says that none was given.
pub(crate) fn backup_dir_text(path: &Option<std::path::PathBuf>) -> String {
    match path {
        Some(p) => format!("the backup folder {p:?} is missing or does not accept files"),
        None => "no backup folder given".to_string(),
    }
}

fn last_failure(last: &Option<IoError>) -> String {
    last.as_ref()
        .map_or_else(String::new, |e| format!("; last failure: {e}"))
}

fn keys_of(pairs: &[(String, serde_json::Value)]) -> String {
    if pairs.is_empty() {
        return "none".to_string();
    }
    pairs
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

impl DriverError {
    /// The temporary items a live set put back before it ended with this error, with their values (schema 0.3.16).
    pub fn restored(&self) -> Option<&[(String, serde_json::Value)]> {
        match self {
            DriverError::LiveInterrupted { restored }
            | DriverError::LiveRestored { restored, .. } => Some(restored),
            _ => None,
        }
    }

    /// What became of the leave frame, when the session had entered the radio's mode (ADR 0033 WP14).
    pub fn leave(&self) -> Option<LeaveOutcome> {
        match self {
            DriverError::Left { leave, .. } => Some(*leave),
            DriverError::LiveRestored { error, .. } => error.leave(),
            _ => None,
        }
    }

    /// The stable code of the error.
    pub fn code(&self) -> &'static str {
        match self {
            DriverError::ImageUnknown => "image-unknown",
            DriverError::ImageSizePlan { .. } => "image-size-plan",
            DriverError::BackupDirMissing { .. } => "backup-dir-missing",
            DriverError::MachineFailed { .. } => "machine-failed",
            DriverError::GateRefused { .. } => "gate-refused",
            DriverError::ModelMismatch { .. } => "model-mismatch",
            DriverError::ModelStringMismatch { .. } => "model-string-mismatch",
            DriverError::ModelConversionFailed { .. } => "model-conversion-failed",
            DriverError::PreserveRefused { .. } => "preserve-refused",
            DriverError::CloneNotDeclared { .. } => "clone-not-declared",
            DriverError::SecretDiffers { .. } => "secret-differs",
            DriverError::PlanDiffers { .. } => "plan-differs",
            DriverError::VariantConfirmationRequired { .. } => "variant-confirmation-required",
            DriverError::ModelAccessRefused { code, .. } => code,
            DriverError::DriftDetected { .. } => "drift-detected",
            DriverError::FirmwareMismatch { .. } => "firmware-mismatch",
            DriverError::FirmwareBelowMinimum { .. } => "firmware-below-minimum",
            DriverError::SizeMismatch { .. } => "size-mismatch",
            DriverError::BackupUnknown => "backup-unknown",
            DriverError::BackupExistsDifferent { .. } => "backup-exists-different",
            DriverError::PayloadExistsDifferent { .. } => "payload-exists-different",
            DriverError::PolicyRefused(_) => "policy-refused",
            DriverError::BackupDigest { .. } => "backup-digest",
            DriverError::WriteDisconnected { .. } => "write-disconnected",
            DriverError::SendAfterDisconnect { .. } => "send-after-disconnect",
            DriverError::AnnouncedBound { .. } => "announced-bound",
            DriverError::ReconnectExhausted { .. } => "reconnect-exhausted",
            DriverError::ReadbackMismatch { .. } => "readback-mismatch",
            DriverError::GeneratedSourceMissing(_) => "generated-source-missing",
            DriverError::ServedBytesDiffer { .. } => "served-bytes-differ",
            DriverError::RateNotFound { .. } => "rate-not-found",
            DriverError::ProbeConfigure => "probe-configure",
            DriverError::UndeclaredRate { .. } => "configure-rate",
            DriverError::LiveKeys(_) => "live-keys",
            DriverError::LiveReadbackMismatch { .. } => "live-readback-mismatch",
            DriverError::LiveLinkNotOptedIn { .. } => "live-link-not-opted-in",
            DriverError::LiveInterrupted { .. } => "live-interrupted",
            DriverError::LiveRestoreFailed { .. } => "live-restore-failed",
            DriverError::LiveRestored { error, .. } => error.code(),
            DriverError::BackupNotRadioRead { .. } => "backup-not-radio-read",
            DriverError::RestoreNotDeclared(_) => "restore-not-declared",
            DriverError::ReadNotDeclared(_) => "read-not-declared",
            DriverError::OperatorValue { code, .. } => code,
            DriverError::SecretMissing { .. } => "secret-missing",
            DriverError::SecretInvalid { .. } => "secret-invalid",
            DriverError::UnlockRefused { .. } => "unlock-refused",
            DriverError::RelockFailed { .. } => "relock-failed",
            DriverError::FileChangeRefused { .. } => "file-change-refused",
            DriverError::ExportDirMissing { .. } => "export-dir-missing",
            DriverError::ExportExistsDifferent { .. } => "export-exists-different",
            DriverError::FileNameUnsafe { .. } => "file-name-unsafe",
            DriverError::RestoreRestartTimeout { .. } => "restore-restart-timeout",
            DriverError::Interrupted => "interrupted",
            DriverError::Left { error, .. } => error.code(),
            DriverError::Pack(_) => "pack",
            DriverError::Io(_) => "io",
            DriverError::PayloadIo { .. } => "payload-io",
            DriverError::BackupIo { .. } => "backup-io",
        }
    }
}

/// The steps of a restore run, in order (schema 0.3.17, P31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStep {
    /// The image write, with every rule of the plain write.
    Write,
    /// The bounded wait for the radio's restart.
    Restart,
    /// The live set of the caller's items in the declared order.
    LiveSet,
}

impl RestoreStep {
    /// The name in the results.
    pub fn name(self) -> &'static str {
        match self {
            RestoreStep::Write => "write",
            RestoreStep::Restart => "restart",
            RestoreStep::LiveSet => "live-set",
        }
    }
}

/// Why a restore run ended: the error of its step, unchanged. `step` is `None` for a refusal before the first step
/// (no declaration, an item outside the declared order, a backup file that is not radio-read, a request error).
#[derive(Debug, Error)]
#[error("{error}")]
pub struct RestoreError {
    /// The step that failed, when a step ran.
    pub step: Option<RestoreStep>,
    /// The error of the step.
    pub error: DriverError,
}

impl RestoreError {
    /// The stable code of the step's error.
    pub fn code(&self) -> &'static str {
        self.error.code()
    }
}

/// The sessions whose re-lock failed, for the text of `relock-failed`: one name, or all of them.
fn relock_sessions(sessions: &[String]) -> String {
    match sessions {
        [one] => format!("{one} session"),
        many => format!("{} sessions", many.join(", ")),
    }
}

/// What the text of `relock-failed` says about the write.
fn relock_tail(written: bool) -> &'static str {
    match written {
        true => "the write was done and verified and is kept; the radio may be left unlocked",
        false => "nothing further was written and the radio may be left unlocked",
    }
}
