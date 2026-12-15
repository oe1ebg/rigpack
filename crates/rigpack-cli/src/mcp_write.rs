//! The write tier of `mcp` (SPEC R14, G3, ADR 0021, docs/SAFETY.md "Tiers"): `radio_write_plan` and `radio_write`. The
//! tools exist only when the server was started with `--allow-write`. Its backups go into the
//! server's backup folder: the product's default one, or `--backup-dir DIR` when given (ADR 0022).
//!
//! How a write goes, in the order the code checks things:
//!
//! 1. **Plan.** `radio_write_plan` (or a write-tier extension tool) runs the dry run of the command line: for an image,
//!    `write` on a private copy **without `--live`**. No port is opened and nothing is sent. A refusal is a tool error
//!    and issues no token. A plan that passes gets a **plan token**: an opaque random value of 256 bits that the
//!    server keeps in memory only. It is single use, valid for 600 seconds, at most 16 are open, and it is bound to
//!    the port, the radio, the sha256 of the planned bytes and every write option.
//! 2. **Write.** `radio_write {token}` checks in this order: the write tier is enabled; no other write runs (before the
//!    token is taken, so a busy server does not burn a token); the token is taken out of the table, so it is gone
//!    whether it is used, refused or expired; the planned file still has the sha256 of the plan. Then it runs the
//!    live command on a private copy of the bytes it just hashed, with the server's own backup directory. **The token
//!    is the confirmation.** The write's own rules (backup read, identity, size, firmware, gate, read-back) are the
//!    driver's: this module runs the command line and adds no frame.
//!
//! A tool takes no backup directory and no confirmation: the schemas are closed, and the command line the tools build
//! passes every value as `--option=value` and the file after `--`, so no value can become another option.

use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::mcp::{
    bo, ext_argv, failure, flag, opt_s, parse_out, path_hashes, props, req_s, st, Args, Ctx, Run,
    Scratch, ToolDef,
};
use crate::OK;

/// Tier text of the write tools.
const WRITE: &str = "write, radio";
/// How long a plan token stays valid.
pub(crate) const TOKEN_LIFETIME: Duration = Duration::from_secs(600);
/// At most this many plans wait for their write at the same time.
pub(crate) const MAX_OPEN_PLANS: usize = 16;

const NOTHING: &str = "Nothing was opened or sent.";

/// The lowercase hex sha256 of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The names of the write tools, whether or not the tier is enabled (an extension may not use them).
pub(crate) fn all_builtin_names() -> Vec<String> {
    vec![
        "radio_write_plan".to_owned(),
        "radio_write".to_owned(),
        "radio_restore_plan".to_owned(),
        "radio_restore".to_owned(),
    ]
}

/// Everything a write is bound to besides the port, the radio and the image.
#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct WriteOptions {
    pub all_blocks: bool,
    /// The host name and the adapter address (hex) a live write lays into the image where the pack declares them
    /// (schema 0.3.14, P33): values only, bound to the token, never printed.
    pub host_name: Option<String>,
    pub adapter_address: Option<String>,
    /// The plan carried the confirmation of a variant difference (`confirm_variant`); a token of a plan without it
    /// never confirms one.
    pub confirm_variant: bool,
    /// The plan carried the explicit permission to write a model that is listed but not verified (P43,
    /// `allow_unverified`); a token of a plan without it never allows one. The driver checks it; no gate sees it.
    pub allow_unverified: bool,
    /// The plan carried the explicit write kind `clone` (P44, `clone`); a token of a plan without it never writes as a
    /// clone. The driver checks it; no gate sees it. A restore carries none.
    pub clone: bool,
    /// The plan carried the explicit permission to write an image whose secret bytes differ from the radio's (P48,
    /// `allow_secret_change`); a token of a plan without it never allows one. The driver checks it; no gate sees it. A
    /// restore carries none.
    pub allow_secret_change: bool,
    /// The operator values of this write (schema 0.3.27, P52), key to decimal text, in key order; bound to the token, so a
    /// live write uses the planned values and no others. Nothing is remembered from an earlier plan. A restore plan
    /// carries its own.
    pub operator_values: Vec<(String, String)>,
    /// The `plan_digest` of the plan's dry run (ADR 0044 S2): the live write gets it as its expected plan, so a run whose
    /// own plan differs ends with `plan-differs` before any frame. It is no tool argument. A restore carries none.
    pub expected_plan: Option<String>,
}

impl std::fmt::Debug for WriteOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteOptions")
            .field("all_blocks", &self.all_blocks)
            .field("confirm_variant", &self.confirm_variant)
            .field("allow_unverified", &self.allow_unverified)
            .field("clone", &self.clone)
            .field("allow_secret_change", &self.allow_secret_change)
            .field("operator_values", &self.operator_values)
            .field("expected_plan", &self.expected_plan)
            .field(
                "host_values",
                &(self.host_name.is_some(), self.adapter_address.is_some()),
            )
            .finish()
    }
}

/// What a plan stands for.
#[derive(Debug, Clone)]
pub(crate) enum PlanKind {
    /// A write of an image file.
    Image {
        port: Option<String>,
        radio: String,
        file: String,
        sha256: String,
        options: WriteOptions,
    },
    /// A restore run of a backup file (schema 0.3.17, P31): one token covers the whole run.
    Restore {
        port: Option<String>,
        radio: String,
        file: String,
        sha256: String,
        items: Vec<(String, Value)>,
        options: WriteOptions,
    },
    /// A write-tier extension tool: its name, its canonical arguments and the sha256 of each existing input file.
    Ext {
        tool: String,
        argv: Vec<String>,
        hashes: Vec<(String, String)>,
    },
}

/// A plan that passed its dry run and waits for `radio_write`.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub kind: PlanKind,
    pub expires: Instant,
}

/// Why a token was refused.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TokenError {
    Unknown,
    Expired,
}

/// The state of the write tier of a server: the backup directory, the open plans and the lock that lets one write run
/// at a time. It lives in the server process only; nothing is stored.
pub(crate) struct WriteTier {
    pub backup_dir: PathBuf,
    pub lifetime: Duration,
    plans: Mutex<HashMap<String, Plan>>,
    pub running: Mutex<()>,
    counter: AtomicU64,
}

impl WriteTier {
    pub(crate) fn new(backup_dir: PathBuf) -> WriteTier {
        WriteTier::with_lifetime(backup_dir, TOKEN_LIFETIME)
    }

    pub(crate) fn with_lifetime(backup_dir: PathBuf, lifetime: Duration) -> WriteTier {
        WriteTier {
            backup_dir,
            lifetime,
            plans: Mutex::new(HashMap::new()),
            running: Mutex::new(()),
            counter: AtomicU64::new(0),
        }
    }

    /// A new opaque token: sha256 over the hashes of two OS-seeded `RandomState`s, a counter, the time and the process.
    pub(crate) fn token(&self) -> String {
        let mut h = Sha256::new();
        for _ in 0..4 {
            let seeded = std::collections::hash_map::RandomState::new();
            h.update(seeded.build_hasher().finish().to_le_bytes());
        }
        h.update(self.counter.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        h.update(now.to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        hex(&h.finalize())
    }

    /// Keep a plan and return its token. Expired plans are dropped first.
    pub(crate) fn issue(&self, kind: PlanKind) -> Result<String, String> {
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        plans.retain(|_, p| p.expires > now);
        if plans.len() >= MAX_OPEN_PLANS {
            return Err(format!(
                "{MAX_OPEN_PLANS} plans wait for their write already; use or let expire one first (a plan token lives {} seconds). {NOTHING}",
                self.lifetime.as_secs()
            ));
        }
        let token = self.token();
        plans.insert(
            token.clone(),
            Plan {
                kind,
                expires: now + self.lifetime,
            },
        );
        Ok(token)
    }

    /// Take a plan out of the table: the token is single use, also when the plan then turns out to be expired.
    pub(crate) fn take(&self, token: &str) -> Result<Plan, TokenError> {
        let plan = self
            .plans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token)
            .ok_or(TokenError::Unknown)?;
        if plan.expires <= Instant::now() {
            return Err(TokenError::Expired);
        }
        Ok(plan)
    }

    /// The number of plans that wait and have not expired.
    #[cfg(test)]
    pub(crate) fn open_plans(&self) -> usize {
        let now = Instant::now();
        self.plans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|p| p.expires > now)
            .count()
    }

    /// The words of a refused token.
    pub(crate) fn refusal(&self, e: &TokenError) -> String {
        match e {
            TokenError::Expired => format!(
                "the plan token has expired (it lives {} seconds) and is now void; plan again. {NOTHING}",
                self.lifetime.as_secs()
            ),
            TokenError::Unknown => format!(
                "unknown plan token: a token is single use, so one that was used or refused before is gone; plan again. {NOTHING}"
            ),
        }
    }
}

// ---- the tool table --------------------------------------------------------------------------------------------------

pub(crate) fn tools() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "radio_write_plan".to_owned(),
            tier: WRITE,
            about: "Plan a write of a radio image file: the dry run of the `write` command (the image must be of a radio of the product; every planned frame goes through the write-path gate). Opens no port and sends nothing. Returns the plan, its plan_digest and a single-use plan token (valid 10 minutes, bound to the port, the radio, the sha256 of the file, every option and the plan_digest), which radio_write needs.".to_owned(),
            schema: props(
                vec![
                    ("port", st("Serial port of the radio (never picked for you, also not when only one port is a programming port; a packet radio needs none; radio_list_ports lists the ports).")),
                    ("file", st("Path of the radio image to write (the raw image as radio_read saves it; found by content).")),
                    ("radio", st("The radio id of the product (default: the one radio whose image this is).")),
                    ("all_blocks", bo("Write every planned block, also those the backup says the radio already holds.")),
                    ("host_name", st("The host name a live write lays into the image where the pack declares one (a value only; the plan needs none, and a value that does not fit its declared size ends the write with generated-source-missing).")),
                    ("adapter_address", st("The adapter address, as hex digits, a live write lays into the image where the pack declares one (a value only).")),
                    ("allow_unverified", bo("Allow, for this write only, a model that the product lists but has not verified (the plan reports model_status and allow_unverified). Without it such a write ends with model-unverified after the backup read, before any write frame. A model the product does not list and a model whose declared allowance is false stay refused with it. radio_write takes no flag: only a plan made with this option lets its token pass that check.")),
                    ("clone", bo("Write as a clone, for this write only (P44): the pack's radio-owned parts of the write kind clone are taken from the radio's backup as well, after the model checks and before the policy check and the read-back. Off by default and never remembered; a pack that declares no clone parts refuses it, also in the plan. The plan lists the declared radio-owned sets and the clone parts. radio_write takes no flag: only a plan made with this option writes as a clone. The restore tools have no such option.")),
                    ("allow_secret_change", bo("Allow, for this write only (P48), an image whose secret bytes differ from the radio's privileged backup (the plan lists the declared secret views and this flag). Without it such a write ends with secret-differs (exit code 4) after the privileged backup read, before the backup is saved and before any write frame; the error names the view, the range and the region, never a byte value. Off by default and never remembered; it reaches no gate, allowlist, write set or image policy. radio_write takes no flag: only a plan made with this option lets its token write such an image. The restore tools have no such option.")),
                    ("operator_values", json!({"type": "object", "additionalProperties": {"type": ["integer", "string"]}, "description": "Operator values for this write only (P52): slot key to a decimal unsigned integer (a number or a decimal string), for a pack that declares the slots. The plan lists the slots and the supplied values and the token is bound to exactly these values; nothing is remembered for a later plan. A restore plan takes its own."})),
                    ("confirm_variant", bo("Confirm, for this write only, that the radio may be a declared variant of the image's model (the plan lists the variants of the image's model). radio_write takes no confirmation: only a plan made with this option lets its token pass that check.")),
                ],
                &["file"],
            ),
            run: Run::Builtin(radio_write_plan),
        },
        ToolDef {
            name: "radio_write".to_owned(),
            tier: WRITE,
            about: "Write the radio with the plan of a plan token from radio_write_plan or a write-tier tool; the token is the confirmation. Refused without a valid token (unknown, used, expired), when another write runs and when the file changed since the plan. Then the live flow of the `write` command: a full backup read into the server's backup directory, the identity and size checks, the write, the read-back and the comparison. A live run whose plan has another plan_digest than the planned one ends with plan-differs before any frame.".to_owned(),
            schema: props(vec![("token", st("The plan token."))], &["token"]),
            run: Run::Builtin(radio_write),
        },
        ToolDef {
            name: "radio_restore_plan".to_owned(),
            tier: WRITE,
            about: "Plan a restore of a backup file: the dry run of the `restore` command (the image write, the bounded wait for the radio's restart and the live sets of `items` in the order the pack declares; the file must be a radio-read container or a raw image of a radio of the product). Opens no port and sends nothing. Returns the three-step plan and a single-use plan token (valid 10 minutes, bound to the port, the radio, the sha256 of the file, the items and every option), which radio_restore needs; radio_write does not accept it.".to_owned(),
            schema: props(
                vec![
                    ("port", st("Serial port of the radio (never picked for you, also not when only one port is a programming port; a packet radio needs none; radio_list_ports lists the ports).")),
                    ("file", st("Path of the backup file to restore (a radio-read container, or a raw image).")),
                    ("radio", st("The radio id of the product (default: the one radio whose file this is).")),
                    ("items", json!({"type": "object", "description": "The live items to set after the restart, key to value; the pack declares the order they are set in.", "additionalProperties": true})),
                    ("allow_unverified", bo("Allow, for this restore only, a model that the product lists but has not verified (the plan reports model_status and allow_unverified). Without it such a restore ends with model-unverified after the backup read, before any write frame. A model the product does not list and a model whose declared allowance is false stay refused with it. radio_restore takes no flag: only a plan made with this option lets its token pass that check.")),
                    ("host_name", st("The host name a live restore lays into the image where the pack declares one (a value only).")),
                    ("adapter_address", st("The adapter address, as hex digits, a live restore lays into the image where the pack declares one (a value only).")),
                    ("operator_values", json!({"type": "object", "additionalProperties": {"type": ["integer", "string"]}, "description": "Operator values for this restore only (P52): slot key to a decimal unsigned integer (a number or a decimal string), for a pack that declares the slots. The plan lists the slots and the supplied values and the token is bound to exactly these values; radio_restore takes none and runs with the planned ones. Nothing is remembered for a later plan."})),
                ],
                &["file"],
            ),
            run: Run::Builtin(radio_restore_plan),
        },
        ToolDef {
            name: "radio_restore".to_owned(),
            tier: WRITE,
            about: "Run the whole restore of the plan of a token from radio_restore_plan; the token is the confirmation. Refused without a valid token (unknown, used, expired, or a write token), when another write runs and when the file changed since the plan. Then the live flow of the `restore` command on the server's backup directory: the write step with every rule of a write, the wait for the restart and the live sets.".to_owned(),
            schema: props(vec![("token", st("The plan token."))], &["token"]),
            run: Run::Builtin(radio_restore),
        },
    ]
}

// ---- helpers ---------------------------------------------------------------------------------------------------------

fn tier<'a>(c: &Ctx<'a>) -> Result<&'a WriteTier, String> {
    c.write
        .ok_or_else(|| format!("the write tier is not enabled on this server. {NOTHING}"))
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

/// The radio of an image: the one named, or the only radio of the product that holds this image.
fn resolve_radio(c: &Ctx, bytes: &[u8], given: Option<&str>) -> Result<String, String> {
    let radios = c.product.radios;
    if let Some(id) = given {
        return if radios.iter().any(|r| r.id() == id) {
            Ok(id.to_owned())
        } else {
            Err(format!("unknown radio {id:?}. {NOTHING}"))
        };
    }
    let found: BTreeSet<&str> = radios
        .iter()
        .filter(|r| r.image_identity(bytes).is_some())
        .map(|r| r.id())
        .collect();
    let mut it = found.into_iter();
    match (it.next(), it.next()) {
        (Some(one), None) => Ok(one.to_owned()),
        _ => Err(format!(
            "the file is not an image of exactly one radio of the product; name the radio. {NOTHING}"
        )),
    }
}

/// The command line of `write` for a plan. Every value goes in as `--option=value` and the file after `--`. With
/// `live` it is the live write on the server's backup folder.
pub(crate) fn write_argv(
    port: Option<&str>,
    radio: &str,
    options: &WriteOptions,
    live: Option<&Path>,
    target: &str,
) -> Vec<String> {
    let mut v = vec!["write".to_owned()];
    if let Some(p) = port {
        v.push(format!("--port={p}"));
    }
    v.push(format!("--radio={radio}"));
    if let Some(dir) = live {
        v.push("--live".into());
        v.push(format!("--backup-dir={}", dir.display()));
    }
    if options.all_blocks {
        v.push("--all-blocks".into());
    }
    // the host values only matter to a live write; a dry run needs none
    if live.is_some() {
        if let Some(h) = &options.host_name {
            v.push(format!("--host-name={h}"));
        }
        if let Some(a) = &options.adapter_address {
            v.push(format!("--adapter-address={a}"));
        }
    }
    if options.confirm_variant {
        v.push("--confirm-variant".into());
    }
    if options.allow_unverified {
        v.push("--allow-unverified".into());
    }
    if options.clone {
        v.push("--clone".into());
    }
    if options.allow_secret_change {
        v.push("--allow-secret-change".into());
    }
    for (k, value) in &options.operator_values {
        v.push(format!("--operator-value={k}={value}"));
    }
    // only the live write compares; a dry run ignores the option
    if let (Some(_), Some(d)) = (live, &options.expected_plan) {
        v.push(format!("--expected-plan={d}"));
    }
    v.push("--".into());
    v.push(target.to_owned());
    v
}

/// A copy of the image in a private directory, for the command to read: the bytes that were hashed are the bytes used.
fn private_copy(bytes: &[u8]) -> Result<(Scratch, String), String> {
    let scratch = Scratch::new()?;
    let path = scratch.file("target.bin");
    std::fs::write(&path, bytes).map_err(|e| format!("{path}: {e}"))?;
    Ok((scratch, path))
}

fn with_token(mut v: Value, token: String, lifetime: Duration) -> Value {
    if !v.is_object() {
        v = json!({ "result": v });
    }
    if let Some(m) = v.as_object_mut() {
        m.insert("plan_token".into(), token.into());
        m.insert("token_valid_seconds".into(), lifetime.as_secs().into());
    }
    v
}

/// The `operator_values` argument of a write plan: key to a non-negative integer or a decimal string, as decimal text in
/// key order. Anything else is refused before the dry run runs.
fn operator_values(a: &Args) -> Result<Vec<(String, String)>, String> {
    let Some(v) = a.get("operator_values") else {
        return Ok(Vec::new());
    };
    let Some(map) = v.as_object() else {
        return Err(format!("`operator_values` must be an object. {NOTHING}"));
    };
    let mut out = Vec::new();
    for (k, v) in map {
        let text = match v {
            Value::Number(n) if n.as_u64().is_some() => n.to_string(),
            Value::String(s) => s.clone(),
            _ => {
                return Err(format!(
                    "`operator_values` {k:?} must be a non-negative integer or a decimal string. {NOTHING}"
                ))
            }
        };
        out.push((k.clone(), text));
    }
    Ok(out)
}

// ---- plan ------------------------------------------------------------------------------------------------------------

fn radio_write_plan(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let tier = tier(c)?;
    let file = req_s(a, "file")?;
    let port = opt_s(a, "port").map(str::to_owned);
    if port.as_deref().is_some_and(|p| p.trim().is_empty()) {
        return Err(format!(
            "`port` is empty: name the serial port (radio_list_ports lists them). {NOTHING}"
        ));
    }
    let bytes = read_file(file).map_err(|e| format!("{e}. {NOTHING}"))?;
    let sha256 = sha256_hex(&bytes);
    let radio = resolve_radio(c, &bytes, opt_s(a, "radio"))?;
    // the MCP server takes no secret: an image whose identity needs an unlock is refused before any port opens
    refuse_unlock(c, &radio, &bytes, true)?;
    // a write never picks a port: a serial radio needs the port named, in the plan as in the write
    if is_serial(c, &radio) && port.is_none() {
        return Err(format!(
            "`port` is required for a serial radio: a write never picks a port (radio_list_ports lists them). {NOTHING}"
        ));
    }
    let mut options = WriteOptions {
        expected_plan: None,
        all_blocks: flag(a, "all_blocks"),
        host_name: opt_s(a, "host_name").map(str::to_owned),
        adapter_address: opt_s(a, "adapter_address").map(str::to_owned),
        confirm_variant: flag(a, "confirm_variant"),
        allow_unverified: flag(a, "allow_unverified"),
        clone: flag(a, "clone"),
        allow_secret_change: flag(a, "allow_secret_change"),
        operator_values: operator_values(a)?,
    };
    let (_scratch, copy) = private_copy(&bytes)?;
    let ran = c.cli(&write_argv(port.as_deref(), &radio, &options, None, &copy));
    if ran.code != OK {
        return Err(format!(
            "{}. {NOTHING}",
            failure(&ran).replace(&copy, file).trim_end_matches('.')
        ));
    }
    let plan = parse_out(&ran.out);
    if plan.get("kind").and_then(Value::as_str) != Some("dry-run") {
        return Err(format!(
            "the dry run did not complete, so there is no plan to write: {}. {NOTHING}",
            ran.out.trim()
        ));
    }
    // the token carries the planned digest; a plan without one cannot be confirmed
    options.expected_plan = plan
        .get("plan_digest")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if options.expected_plan.is_none() {
        return Err(format!(
            "the dry run reported no plan_digest, so there is no plan to write. {NOTHING}"
        ));
    }
    let token = tier.issue(PlanKind::Image {
        port,
        radio,
        file: file.to_owned(),
        sha256: sha256.clone(),
        options,
    })?;
    let mut v = with_token(plan, token, tier.lifetime);
    if let Some(m) = v.as_object_mut() {
        m.insert("file_sha256".into(), sha256.into());
    }
    Ok(v)
}

/// The refusal of a write or restore of `image` whose identity has a required unlock slot, as a tool error that says
/// that nothing was opened or sent (ADR 0040 WP-A4).
fn refuse_unlock(c: &Ctx, radio: &str, image: &[u8], write: bool) -> Result<(), String> {
    let identity = c
        .product
        .radios
        .iter()
        .find(|r| r.id() == radio)
        .and_then(|r| r.image_identity(image));
    match crate::mcp::unlock_refusal(c, radio, identity, write) {
        Some(m) => Err(m),
        None => Ok(()),
    }
}

/// Whether the product's radio `id` is on a serial line.
fn is_serial(c: &Ctx, id: &str) -> bool {
    c.product
        .radios
        .iter()
        .find(|r| r.id() == id)
        .is_some_and(|r| matches!(r.link(), Ok(crate::radio::Link::Stream(..))))
}

/// The command line of `restore` for a plan: every value as `--option=value`, the file after `--`.
pub(crate) fn restore_argv(
    port: Option<&str>,
    radio: &str,
    items: &[(String, Value)],
    options: &WriteOptions,
    live: Option<&Path>,
    target: &str,
) -> Vec<String> {
    let mut v = vec!["restore".to_owned()];
    if let Some(p) = port {
        v.push(format!("--port={p}"));
    }
    v.push(format!("--radio={radio}"));
    for (k, value) in items {
        v.push(format!("--set={k}={value}"));
    }
    if let Some(dir) = live {
        v.push("--live".into());
        v.push(format!("--backup-dir={}", dir.display()));
        if let Some(h) = &options.host_name {
            v.push(format!("--host-name={h}"));
        }
        if let Some(a) = &options.adapter_address {
            v.push(format!("--adapter-address={a}"));
        }
    }
    if options.allow_unverified {
        v.push("--allow-unverified".into());
    }
    for (k, value) in &options.operator_values {
        v.push(format!("--operator-value={k}={value}"));
    }
    v.push("--".into());
    v.push(target.to_owned());
    v
}

fn radio_restore_plan(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let tier = tier(c)?;
    let file = req_s(a, "file")?;
    let port = opt_s(a, "port").map(str::to_owned);
    if port.as_deref().is_some_and(|p| p.trim().is_empty()) {
        return Err(format!(
            "`port` is empty: name the serial port (radio_list_ports lists them). {NOTHING}"
        ));
    }
    let bytes = read_file(file).map_err(|e| format!("{e}. {NOTHING}"))?;
    let sha256 = sha256_hex(&bytes);
    let image = c
        .product
        .radios
        .iter()
        .find_map(|r| r.backup_image(&bytes))
        .unwrap_or_else(|| bytes.clone());
    let radio = resolve_radio(c, &image, opt_s(a, "radio"))?;
    // the MCP server takes no secret: an image whose identity needs an unlock is refused before any port opens
    refuse_unlock(c, &radio, &image, true)?;
    // a restore never picks a port: a serial radio needs the port named, a packet radio needs none
    if is_serial(c, &radio) && port.is_none() {
        return Err(format!(
            "`port` is required for a serial radio: a restore never picks a port (radio_list_ports lists them). {NOTHING}"
        ));
    }
    let items: Vec<(String, Value)> = a
        .get("items")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let options = WriteOptions {
        host_name: opt_s(a, "host_name").map(str::to_owned),
        adapter_address: opt_s(a, "adapter_address").map(str::to_owned),
        allow_unverified: flag(a, "allow_unverified"),
        operator_values: operator_values(a)?,
        ..WriteOptions::default()
    };
    let (_scratch, copy) = private_copy(&bytes)?;
    let ran = c.cli(&restore_argv(
        port.as_deref(),
        &radio,
        &items,
        &options,
        None,
        &copy,
    ));
    if ran.code != OK {
        return Err(format!(
            "{}. {NOTHING}",
            failure(&ran).replace(&copy, file).trim_end_matches('.')
        ));
    }
    let plan = parse_out(&ran.out);
    if plan.get("kind").and_then(Value::as_str) != Some("restore-dry-run") {
        return Err(format!(
            "the dry run did not complete, so there is no plan to restore: {}. {NOTHING}",
            ran.out.trim()
        ));
    }
    let token = tier.issue(PlanKind::Restore {
        port,
        radio,
        file: file.to_owned(),
        sha256: sha256.clone(),
        items,
        options,
    })?;
    let mut v = with_token(plan, token, tier.lifetime);
    if let Some(m) = v.as_object_mut() {
        m.insert("file_sha256".into(), sha256.into());
    }
    Ok(v)
}

fn radio_restore(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let tier = tier(c)?;
    let token = req_s(a, "token")?;
    let _running = match tier.running.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err(format!(
                "another write is running on this server; wait for it to end. {NOTHING}"
            ))
        }
    };
    let plan = tier.take(token).map_err(|e| tier.refusal(&e))?;
    let PlanKind::Restore {
        port,
        radio,
        file,
        sha256,
        items,
        options,
    } = plan.kind
    else {
        return Err(format!(
            "the token is not a restore plan token; radio_restore takes only a token of radio_restore_plan, and this token is void now. {NOTHING}"
        ));
    };
    let bytes = read_file(&file).map_err(|e| format!("{e}; the plan token is void. {NOTHING}"))?;
    if sha256_hex(&bytes) != sha256 {
        return Err(format!(
            "{file} has changed since the plan (its sha256 is not the planned one); the plan token is void, plan again. {NOTHING}"
        ));
    }
    let image = c
        .product
        .radios
        .iter()
        .find_map(|r| r.backup_image(&bytes))
        .unwrap_or_else(|| bytes.clone());
    refuse_unlock(c, &radio, &image, true).map_err(|e| format!("{e} The plan token is void."))?;
    let (_scratch, copy) = private_copy(&bytes)?;
    let ran = c.cli(&restore_argv(
        port.as_deref(),
        &radio,
        &items,
        &options,
        Some(&tier.backup_dir),
        &copy,
    ));
    if ran.code != OK {
        return Err(format!(
            "{} (exit code {})",
            failure(&ran).replace(&copy, &file),
            ran.code
        ));
    }
    Ok(parse_out(&ran.out))
}

/// A call of a write-tier extension tool: its dry run, and when that passes, a plan token.
pub(crate) fn ext_plan(c: &mut Ctx, index: usize, a: &Args) -> Result<Value, String> {
    let tier = tier(c)?;
    let e = c.product.extensions[index];
    let spec = e.command();
    let argv = ext_argv(spec, a);
    let hashes = path_hashes(spec, a).map_err(|e| format!("{e}. {NOTHING}"))?;
    let mut line = vec![spec.name.to_owned()];
    line.extend(argv.iter().cloned());
    let ran = c.cli(&line);
    if ran.code != OK {
        return Err(format!(
            "{}. {NOTHING}",
            failure(&ran).trim_end_matches('.')
        ));
    }
    let token = tier.issue(PlanKind::Ext {
        tool: spec.name.to_owned(),
        argv,
        hashes,
    })?;
    Ok(with_token(parse_out(&ran.out), token, tier.lifetime))
}

// ---- write -----------------------------------------------------------------------------------------------------------

fn radio_write(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    // (1) the write tier is enabled
    let tier = tier(c)?;
    let token = req_s(a, "token")?;
    // (2) one write at a time on this server; checked before the token is taken, so a busy server does not burn a token
    let _running = match tier.running.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err(format!(
                "another write is running on this server; wait for it to end. {NOTHING}"
            ))
        }
    };
    // (3) from here the token is gone, whatever happens next
    let plan = tier.take(token).map_err(|e| tier.refusal(&e))?;
    match plan.kind {
        PlanKind::Restore { .. } => Err(format!(
            "the token is a restore plan token; radio_write does not take it, and the token is void now. {NOTHING}"
        )),
        PlanKind::Image {
            port,
            radio,
            file,
            sha256,
            options,
        } => {
            // (4) the file is the planned one
            let bytes =
                read_file(&file).map_err(|e| format!("{e}; the plan token is void. {NOTHING}"))?;
            if sha256_hex(&bytes) != sha256 {
                return Err(format!(
                    "{file} has changed since the plan (its sha256 is not the planned one); the plan token is void, plan again. {NOTHING}"
                ));
            }
            // (4b) a plan token of an image that needs an unlock cannot exist (the plan refuses it); refuse it here too
            refuse_unlock(c, &radio, &bytes, true)
                .map_err(|e| format!("{e} The plan token is void."))?;
            // (5) the live write, on a copy of the bytes just hashed
            let (_scratch, copy) = private_copy(&bytes)?;
            let ran = c.cli(&write_argv(
                port.as_deref(),
                &radio,
                &options,
                Some(&tier.backup_dir),
                &copy,
            ));
            if ran.code != OK {
                return Err(format!(
                    "{} (exit code {})",
                    failure(&ran).replace(&copy, &file),
                    ran.code
                ));
            }
            Ok(parse_out(&ran.out))
        }
        PlanKind::Ext { tool, argv, hashes } => {
            for (path, planned) in &hashes {
                let now = read_file(path)
                    .map_err(|e| format!("{e}; the plan token is void. {NOTHING}"))?;
                if &sha256_hex(&now) != planned {
                    return Err(format!(
                        "{path} has changed since the plan (its sha256 is not the planned one); the plan token is void, plan again. {NOTHING}"
                    ));
                }
            }
            let mut line = vec![
                tool,
                "--live".to_owned(),
                format!("--backup-dir={}", tier.backup_dir.display()),
            ];
            line.extend(argv);
            let ran = c.cli(&line);
            if ran.code != OK {
                return Err(format!("{} (exit code {})", failure(&ran), ran.code));
            }
            Ok(parse_out(&ran.out))
        }
    }
}

#[cfg(test)]
#[path = "mcp_write_tests.rs"]
mod tests;
