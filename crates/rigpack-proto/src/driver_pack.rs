//! What a pack supplies to the driver of `rigpack-io` (SPEC R10, ADR 0014): [`DriverPack`], an extension of the
//! compiled-in gate pack type [`GatePack`].
//!
//! The driver is radio-neutral. It learns the identity of an image (model, firmware, size) from the pack, gets its
//! read and write machines from the pack's factories, gates every frame with the pack's [`Session`] and leaves the
//! volatile ranges of the pack's regions out of the read-back compare. A write machine is built only from an
//! [`ApprovedImage`]: no item of this trait takes raw image bytes for writing.
//!
//! A pack whose write session announces a length (a transfer length, say) can tell the driver through
//! [`DriverPack::announced`]. The driver then narrows that session bound for the rest of the write session (ADR 0012,
//! ADR 0014): a bound only narrows, never widens, and a bound the static session lacks is never added.
//!
//! A pack with live items supplies the machines of a live get and a live set through
//! [`DriverPack::live_get_machine`] and [`DriverPack::live_set_machine`] (ADR 0017). Both have a default that is a
//! pack error. A pack whose live-set machine sends its set frames only after other frames (an enter frame, say) lists
//! them through [`DriverPack::live_set_frames`], so the driver's pre-flight gates them on the write path before any line
//! opens. The default lists none.
//!
//! A pack whose protocol declares a serial rate search (schema 0.3.2) supplies the probe machine of its search through
//! [`DriverPack::probe_machine`]. The driver runs it on a line it has set to each candidate rate, behind the read-path
//! gate built with the empty session: the identity of the radio is not known before the probe answers.
//!
//! A pack that can tell who a radio is without reading its image supplies the identify machine through
//! [`DriverPack::identify_machine`] (ADR 0023). It runs behind the same empty-session read-path gate, ends with
//! `Done(Outcome::Identity(..))`, and leaves `firmware` at `""` and `size` at 0 where the exchange does not tell
//! them. The default is a pack error.
//!
//! A pack whose protocol declares generations (schema 0.3.11, [`crate::generation`]) picks the machines and the gate
//! session of a run from the identity in its factories and in [`DriverPack::session`], and tells the driver its
//! minimum firmware through [`DriverPack::minimum_firmware`].
//!
//! A pack with a variant set (schema 0.3.12, [`crate::variant`]) returns it from [`DriverPack::variants`].
//!
//! A pack with read-back declarations (schema 0.3.13, [`crate::readback`]) returns those of an identity from
//! [`DriverPack::readback`] and supplies the machines of its privileged read and of its drift check; all three default
//! to none.
//!
//! A pack with generated values (schema 0.3.14, [`crate::generated`]) returns those of an identity from
//! [`DriverPack::generated`]; it defaults to none.
//!
//! A pack with a request-driven write (schema 0.3.15, [`crate::request_write`]) returns the declaration of an identity from
//! [`DriverPack::request_write`]; it defaults to none.
//!
//! A pack with live-set options (schema 0.3.16, [`crate::live_set`]) returns those of an identity from
//! [`DriverPack::live_set_options`]; it defaults to none.
//!
//! A pack with a restore declaration (schema 0.3.17, [`crate::restore`]) returns that of an identity from
//! [`DriverPack::restore`], and tells the driver the embedded image and the state marker of a backup file through
//! [`DriverPack::backup_state`]; both default to none.
//!
//! A pack whose protocol declares unlock entries (schema 0.3.33, [`crate::unlock`]) supplies the unlock and re-lock
//! frames without the secret and the checks of their answers ([`DriverPack::unlock_frame`],
//! [`DriverPack::relock_frame`], [`DriverPack::accepts_unlock_answer`], [`DriverPack::accepts_relock_answer`]); all
//! four default to nothing. The pack never receives the secret.
//!
//! Every pack supplies the status and the allowances of its models through [`DriverPack::model_access`] (schema 0.3.24,
//! P43); it has no default.
//!
//! A pack with model compatibility pairs (schema 0.3.25, P45, [`crate::compat`]) returns the set from
//! [`DriverPack::compat`] and runs a convert pair's rule through [`DriverPack::convert_image`]; both default to nothing.
//!
//! A pack with radio-owned parts (schema 0.3.26, P44, [`crate::preserve`]) returns the declaration from
//! [`DriverPack::radio_owned`]; it defaults to nothing.
//!
//! A read has a [`ReadMode`] (ADR 0032): `plan` (the pack's [`DriverPack::read_machine`], the default), `radio-started`
//! (the radio sends first, [`DriverPack::radio_started_machine`], schema 0.3.10) or `grown` (the total size comes from
//! the first block, [`DriverPack::growing_machine`] and [`DriverPack::grown_identity`], schema 0.3.6). The acknowledgement
//! of a radio-started read is a read-path frame: the pack lists it in its `read_allowlist`. A write run and its backup
//! read always use the plan read. The three items of the two other modes have defaults that are a pack error.

use rigpack_spec::Region;

use crate::error::{ProtoError, Result};
use crate::gate::{GatePack, Session};
use crate::generated::GeneratedValues;
use crate::live_set::LiveSetOptions;
use crate::machine::Machine;
use crate::readback::Readback;
use crate::request_write::RequestWrite;
use crate::restore::Restore;
use crate::variant::VariantSet;
use crate::write_policy::ApprovedImage;

fn no_live_items() -> ProtoError {
    ProtoError::Spec {
        step: "live".to_string(),
        message: "the pack has no live items".to_string(),
    }
}

/// How a read runs (ADR 0032). The plan read is the default and is never replaced by one of the others on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadMode {
    /// The read plan of the pack: the host asks for every block.
    #[default]
    Plan,
    /// The radio starts the send: the machine waits for its first frame and acknowledges each data frame.
    RadioStarted,
    /// The total size comes from the first block, within the limits of `read_growth`.
    Grown,
    /// The total size comes from the answer to a prepare step (schema 0.3.20, P41): the pack's
    /// [`DriverPack::prepared_machine`].
    Prepared,
    /// The prepared read with the size that the prepare answer announces (R8.11): the same machine on the read path;
    /// the expected size is the announced size, which lies inside the declared `min_size` and `max_size`. The size of
    /// the caller's expected identity is not used; the model still is.
    PreparedAnnounced,
}

impl ReadMode {
    /// The names of the modes, as the shells and the bindings spell them.
    pub const NAMES: [&'static str; 5] = [
        "plan",
        "radio-started",
        "grown",
        "prepared",
        "prepared-announced",
    ];

    /// The name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            ReadMode::Plan => "plan",
            ReadMode::RadioStarted => "radio-started",
            ReadMode::Grown => "grown",
            ReadMode::Prepared => "prepared",
            ReadMode::PreparedAnnounced => "prepared-announced",
        }
    }

    /// The mode of a name, or `None` for an unknown one.
    pub fn parse(name: &str) -> Option<ReadMode> {
        match name {
            "plan" => Some(ReadMode::Plan),
            "radio-started" => Some(ReadMode::RadioStarted),
            "grown" => Some(ReadMode::Grown),
            "prepared" => Some(ReadMode::Prepared),
            "prepared-announced" => Some(ReadMode::PreparedAnnounced),
            _ => None,
        }
    }
}

/// The identity of an image or of a radio's backup, as the pack reads it from the bytes, or of a radio as an identify
/// machine reads it from the exchange (`Outcome::Identity`): there `firmware` is `""` and `size` is 0 where the pack
/// cannot tell them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The model (a code of the pack's spec).
    pub model: String,
    /// The firmware, as the image holds it.
    pub firmware: String,
    /// The size of the pack's read plan for the model, in bytes.
    pub size: usize,
}

/// A compiled-in pack type the driver can run. Used as a generic parameter only; it has no run-time value.
pub trait DriverPack: GatePack {
    /// The identity of `image`, or `None` when the pack cannot tell its model.
    fn identity(image: &[u8]) -> Option<Identity>;

    /// The verification status and the two allowances of a model code (schema 0.3.24, P43, ADR 0033 approval (c)). The
    /// status comes from the pack's version dictionary, the allowances from its protocol's `model_access`. The driver
    /// applies the write-policy decision to it. It is compile-time pack data, with no default, so a pack cannot
    /// silently treat its models as verified or unknown.
    fn model_access(model: &str) -> crate::model_access::ModelAccess;

    /// The pack's compile-time embedded spec (the one its codec uses). The driver takes the declared model status only
    /// from it: it compares the status that [`DriverPack::model_access`] returns with `spec().model_status(model)` and
    /// refuses a better one with a pack error. It has no default, so every pack, also a product's, implements it. No
    /// caller, file or environment variable supplies the spec at run time.
    fn spec() -> &'static rigpack_spec::Spec;

    /// The model compatibility set the pack declares (schema 0.3.25, P45, ADR 0033 approval (e)): the model-string
    /// positions and the directed pairs of an image model and a radio model with the outcome write as is or convert. A
    /// pair that is not declared is a `model-mismatch`. It is compile-time pack data: nothing at run time adds a pair
    /// or changes an outcome. It defaults to the empty set.
    fn compat() -> crate::compat::CompatSet {
        crate::compat::CompatSet::default()
    }

    /// The radio-owned declaration the pack makes (schema 0.3.26, P44, ADR 0033 approval (d)): ordered sets chosen by
    /// markers, each with whole ranges and bit merges taken from the radio's backup, and the parts of the `clone` write
    /// kind. It is compile-time pack data: nothing at run time adds a set, a part, a marker or a kind. It defaults to
    /// the empty declaration.
    fn radio_owned() -> crate::preserve::RadioOwned {
        crate::preserve::RadioOwned::default()
    }

    /// The operator value slots declared for `identity` (schema 0.3.27, P52, ADR 0033 WP20): values the operator
    /// supplies for one write, each filled into a declared field of a frame that a `write_set` rule already admits.
    /// It is compile-time pack data: nothing at run time adds, widens or changes a slot, and nothing is remembered
    /// across runs. It defaults to none.
    fn operator_slots(_identity: &Identity) -> Vec<crate::operator_value::OperatorSlot> {
        Vec::new()
    }

    /// The unlock frame of an unlock entry (schema 0.3.33, P58, ADR 0040 WP-A2) for `identity`, **without the secret**:
    /// a complete frame of the entry's unlock layout whose secret field holds any placeholder bytes. The kit fills the
    /// secret into the declared field and recomputes the declared checksum ([`crate::UnlockEntry::fill_secret`]);
    /// pack code never receives the secret. The default supplies none.
    fn unlock_frame(_identity: &Identity, _entry: &crate::unlock::UnlockEntry) -> Option<Vec<u8>> {
        None
    }

    /// The re-lock frame of an unlock entry that declares one (schema 0.3.33), complete and without any secret. The
    /// default supplies none.
    fn relock_frame(_identity: &Identity, _entry: &crate::unlock::UnlockEntry) -> Option<Vec<u8>> {
        None
    }

    /// Whether `answer` accepts the unlock of `entry` (schema 0.3.33): the pack's compiled-in check. The default
    /// accepts nothing.
    fn accepts_unlock_answer(_entry: &crate::unlock::UnlockEntry, _answer: &[u8]) -> bool {
        false
    }

    /// Whether `answer` accepts the re-lock of `entry` (schema 0.3.33). The default accepts nothing.
    fn accepts_relock_answer(_entry: &crate::unlock::UnlockEntry, _answer: &[u8]) -> bool {
        false
    }

    /// The image of a convert outcome (schema 0.3.25, P45): runs exactly the conversion rule `conversion` with the
    /// declared `params` over `image` (the user's image), with the radio's backup `template` as the base, and returns the
    /// converted image bytes. A pack that declares no convert pair needs no implementation: the default refuses.
    fn convert_image(
        conversion: &str,
        params: &std::collections::BTreeMap<String, i64>,
        image: &[u8],
        template: &[u8],
    ) -> Result<Vec<u8>> {
        let _ = (params, image, template);
        Err(ProtoError::Spec {
            step: "model_compatibility".to_string(),
            message: format!("this pack cannot run the conversion {conversion:?}"),
        })
    }

    /// A machine that reads the whole image of a radio of this identity (a backup or a read-back).
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>>;

    /// The machine of a radio-started read (schema 0.3.10): it sends nothing until the radio's first frame, then
    /// acknowledges each data frame with a frame of the pack's `read_allowlist` and ends with `Done(Outcome::Image)`
    /// of the plan's size. The default is a pack error: the pack has no radio-started read.
    fn radio_started_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "radio_started".to_string(),
            message: "the pack has no radio-started read".to_string(),
        })
    }

    /// The operator hints of the radio-started read: what the person at the radio does, in order. The default is none.
    fn radio_started_hints() -> Vec<String> {
        Vec::new()
    }

    /// The machine of a grown read (schema 0.3.6): the first block declares the total size within the limits of
    /// `read_growth`; it ends with `Done(Outcome::Image)` of that total, or fails with `image-size` after the first
    /// block. The default is a pack error: the pack has no growing read.
    fn growing_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "read_growth".to_string(),
            message: "the pack has no growing read".to_string(),
        })
    }

    /// The machine of a prepared read (schema 0.3.20, P41): the size comes from the answer to the prepare step after
    /// the declared wait; it ends with `Done(Outcome::Image)` of that size, or fails with `timeout` at the prepare step
    /// or `unexpected-answer` at the size source, before any block read. The default is a pack error.
    fn prepared_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "prepared_read".to_string(),
            message: "the pack has no prepared read".to_string(),
        })
    }

    /// The machine of a diagnostic read of `region` (schema 0.3.20, P40): it ends with `Done(Outcome::Image)` of the
    /// region bytes. The default is a pack error: the pack has no diagnostic read.
    fn diagnostic_machine(_region: u32) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "diagnostic_read".to_string(),
            message: "the pack has no diagnostic read".to_string(),
        })
    }

    /// The machine of a record read of `id` and `sub` (schema 0.3.20, P46): it ends with `Done(Outcome::Image)` of the
    /// record bytes. The default is a pack error: the pack has no record read.
    fn record_machine(_id: u32, _sub: u32) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "record_read".to_string(),
            message: "the pack has no record read".to_string(),
        })
    }

    /// The machine of the file list (schema 0.3.23, P42): it ends with `Done(Outcome::Values(..))`, one item per entry.
    /// The default is a pack error: the pack has no file session.
    fn files_list_machine() -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "file_session".to_string(),
            message: "the pack has no file session".to_string(),
        })
    }

    /// The machine of the export of the file `index` (schema 0.3.23, P42): it ends with `Done(Outcome::Image)` of the
    /// file bytes, and sets the returned name handle to the entry's name when it accepts the entry answer. The default
    /// is a pack error: the pack has no file session.
    fn files_export_machine(_index: usize) -> Result<(Box<dyn Machine>, crate::FileName)> {
        Err(ProtoError::Spec {
            step: "file_session".to_string(),
            message: "the pack has no file session".to_string(),
        })
    }

    /// The file session declaration of the pack: `None` when it declares none.
    fn file_decl() -> Option<crate::FileDecl> {
        None
    }

    /// The declared diagnostic regions, record ids and sub-selectors of the pack, for the driver's check before
    /// anything is opened: `None` when the pack declares no such read.
    fn diagnostic_decl() -> Option<crate::DiagnosticDecl> {
        None
    }

    /// The record declaration of the pack: `None` when it declares no record read.
    fn record_decl() -> Option<crate::RecordDecl> {
        None
    }

    /// The device-info declaration of the pack (schema 0.3.21, P47): `None` when it declares none.
    fn device_info_decl() -> Option<crate::DeviceInfoDecl> {
        None
    }

    /// The identity of a grown image, whose length may differ from the plan's: `size` is the image length. `None`
    /// when the pack cannot tell. The default is none.
    fn grown_identity(_image: &[u8]) -> Option<Identity> {
        None
    }

    /// A machine that writes `image` to a radio of this identity. The image is approved by the pack's image policy;
    /// this is the only way to a write machine.
    fn write_machine(identity: &Identity, image: ApprovedImage) -> Result<Box<dyn Machine>>;

    /// A machine that writes `image` to a radio of this identity and fills the checked operator `values` (schema
    /// 0.3.27, P52) into the declared fields of its frames, with [`crate::OperatorSlot::fill`]. The driver calls it
    /// instead of [`DriverPack::write_machine`] and has checked `values` against [`DriverPack::operator_slots`]. The
    /// filled frame still passes the unchanged write-path gate. The default ignores the values: a pack without slots
    /// keeps its write machine unchanged.
    fn write_machine_with(
        identity: &Identity,
        image: ApprovedImage,
        values: &crate::operator_value::OperatorValues,
    ) -> Result<Box<dyn Machine>> {
        let _ = values;
        Self::write_machine(identity, image)
    }

    /// The minimum firmware the pack declares (schema 0.3.11, [`crate::Generations::minimum`]). The driver refuses a
    /// known firmware below it with `firmware-below-minimum`, before any write-path frame, and refuses a write whose
    /// image firmware is not known. The default is none.
    fn minimum_firmware() -> Option<String> {
        None
    }

    /// The variant set the pack declares (schema 0.3.12, P34, ADR 0027): the unordered model pairs that differ only in
    /// declared variant fields. The driver passes such a model difference of a write only when the operator confirmed
    /// it for that write; every other difference is a `model-mismatch`. The set is compiled in: nothing at run time
    /// adds to it. The default is empty.
    fn variants() -> VariantSet {
        VariantSet::default()
    }

    /// The read-back declarations of the identity's model (schema 0.3.13, P32): per-bit masks and commit-rewritten
    /// ranges that the read-back compare tolerates and counts, a secret view and a drift check. They are compiled in:
    /// nothing at run time adds, widens or switches off one. The default declares nothing, so the compare is the
    /// volatile-only compare.
    fn readback(_identity: &Identity) -> Readback {
        Readback::default()
    }

    /// The generated values of the identity's model (schema 0.3.14, P33): values the driver lays into the image before
    /// the image policy from one snapshot of the sources. They are compiled in: nothing at run time adds, moves or
    /// switches off one. The default declares nothing.
    fn generated(_identity: &Identity) -> GeneratedValues {
        GeneratedValues::default()
    }

    /// The request-driven write of the identity (schema 0.3.15, P26): `Some` when the pack's [`DriverPack::write_machine`]
    /// for this identity is request driven. The declaration is compiled in; the driver checks every data frame of such a
    /// write against the approved image before the gate. The default is none: the write is host driven.
    fn request_write(_identity: &Identity) -> Option<RequestWrite> {
        None
    }

    /// The live-set options of the identity's model (schema 0.3.16, P30): the temporary items a live set restores to
    /// their backup value, and the link items with their opt-ins. The declaration is compiled in. A pack with options for
    /// a model builds the tolerant machines of [`LiveMemory`](crate::LiveMemory) for it. The default declares nothing:
    /// the live set keeps the rules it had before.
    fn live_set_options(_identity: &Identity) -> LiveSetOptions {
        LiveSetOptions::default()
    }

    /// The restore declaration of the identity's model (schema 0.3.17, P31): the order of the live items a restore run
    /// sets after the image write and the bounds of the restart wait. The declaration is compiled in. The default is
    /// none: the model has no restore run.
    fn restore(_identity: &Identity) -> Option<Restore> {
        None
    }

    /// The backup-file hook (F25): for a file of the pack's container format, the embedded image and the value of its
    /// state marker (`Some(true)` when the state is radio-read, `Some(false)` for any other state, including a stored
    /// value outside the enum). `None` for a file without a marker (a raw image). The default is none: every file is
    /// taken as a raw image.
    fn backup_state(_file: &[u8]) -> Option<(Vec<u8>, bool)> {
        None
    }

    /// The machine of the privileged read of a model with a secret view: it reads the whole image like
    /// [`DriverPack::read_machine`] and sends only frames of the pack's `read_allowlist` that the read-path gate admits
    /// with the view's read-only opt-in enabled; its image holds the secret ranges in full. The driver runs it for the
    /// read, the backup and the read-back of such a model. The default is a pack error.
    fn privileged_read_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "readback".to_string(),
            message: "the pack has no privileged read".to_string(),
        })
    }

    /// The machine of the drift-check session of a model with a drift check: it reads the declared ranges, sends the
    /// declared command and reads the ranges again, with read-allowlist frames only. It ends with
    /// `Done(Outcome::Image(bytes))`, where `bytes` are the ranges read before the command followed by the ranges read
    /// after it ([`crate::readback::gather`] order). The driver compares the two halves. The default is a pack error.
    fn drift_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "readback".to_string(),
            message: "the pack has no drift check".to_string(),
        })
    }

    /// The machine of the verification read of a model with one (schema 0.3.29, ADR 0039): a read-path session that sends
    /// only frames of the pack's `read_allowlist` that the read-path gate admits with the verification read's read-only
    /// opt-in enabled, never a `write_set` entry. The driver runs it after the normal read-back. It ends with
    /// `Done(Outcome::Image(bytes))`, where `bytes` are the declared ranges ([`crate::readback::gather`] order). The
    /// driver replaces those ranges of the read-back with them and compares them exactly
    /// ([`crate::readback::compare_verified`]). A failed, short or interrupted run ends the write as a failed read-back.
    /// The default is a pack error.
    fn verification_machine(_identity: &Identity) -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "readback".to_string(),
            message: "the pack has no verification read".to_string(),
        })
    }

    /// The gate session (opt-ins, target, bounds) of a run for this identity. It only narrows the gate. A pack with
    /// protocol generations derives the target of a generation from the identity here: the entries of one generation
    /// carry targets that only that generation's sessions use. This is the only way a generation reaches the gate.
    fn session(identity: &Identity) -> Session<'_>;

    /// The regions of the identity's layout (their volatile ranges are left out of the read-back compare).
    fn regions(identity: &Identity) -> &'static [Region];

    /// The session bound a gated write-path frame announces, and its value: `Some((bound, value))` for a frame that
    /// carries a length the rest of the write session must keep to. The driver calls it only on the write path, for
    /// the bytes of each frame the gate admitted, in order. The default announces nothing.
    fn announced(_frame: &[u8]) -> Option<(&'static str, u64)> {
        None
    }

    /// A machine that reads the live items `keys` of a radio of this identity (ADR 0017). It supplies the values in
    /// the order of `keys`. The default is a pack error: the pack has no live items.
    fn live_get_machine(_identity: &Identity, _keys: &[&str]) -> Result<Box<dyn Machine>> {
        Err(no_live_items())
    }

    /// A machine that sets the live items of `pairs` on a radio of this identity (ADR 0017). The driver gates every
    /// frame of it on the write path. The default is a pack error: the pack has no live items.
    fn live_set_machine(
        _identity: &Identity,
        _pairs: &[(&str, serde_json::Value)],
    ) -> Result<Box<dyn Machine>> {
        Err(no_live_items())
    }

    /// The set frames the [`DriverPack::live_set_machine`] of `pairs` sends, byte for byte. The driver's pre-flight
    /// gates every one of them on the write path before any line opens, in addition to the machine's first batch; a
    /// refusal ends the run there. It only adds checks: it sends nothing and admits nothing, and every frame the machine
    /// sends is still gated when it is sent. The default is empty: the pre-flight sees the first batch only.
    fn live_set_frames(
        _identity: &Identity,
        _pairs: &[(&str, serde_json::Value)],
    ) -> Result<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }

    /// The probe machine of the pack's serial rate search: it sends the ident of the probe sequence and ends with
    /// `Done` on an accepted answer. It emits no `Configure` (the driver sets the line to each candidate). The default
    /// is a pack error: the pack has no probe.
    fn probe_machine() -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "rate_search".to_string(),
            message: "the pack has no probe machine".to_string(),
        })
    }

    /// The pack's event definitions, resolved against its field dictionary, for the report layer to decode event
    /// bodies (ADR 0040, information only). Nothing in the driver, gate or machines reads them. The default is empty:
    /// no event is decoded.
    fn event_defs() -> Vec<crate::EventDef> {
        Vec::new()
    }

    /// The identify machine of the pack (ADR 0023): it asks the radio who it is and ends with
    /// `Done(Outcome::Identity(..))`. The driver runs it behind the read-path gate of the empty session (no opt-in, no
    /// target, no bounds), so it sends only frames of the pack's `read_allowlist` that this session admits, emits no
    /// `SaveBackup` and at most one `Configure`, at its start. The `firmware` of its identity is `""` and its `size` is
    /// 0 where the exchange does not tell them. The default is a pack error: the pack has no identify machine.
    fn identify_machine() -> Result<Box<dyn Machine>> {
        Err(ProtoError::Spec {
            step: "identify".to_string(),
            message: "the pack has no identify machine".to_string(),
        })
    }
}
