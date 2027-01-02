//! `rigpack-cli`: the command line shell of rigpack (SPEC R13), as a library. A product (a binary crate that lists
//! its packs) builds one static [`Product`] and calls [`main`], or [`run`] in a test.
//!
//! * The file subcommands `detect`, `check`, `info`, `dump`, `diff`, `export`, `import` and `convert` call the
//!   operations of `rigpack-codec` on the product's compiled [`Kit`]. Without `--json` they print text. With
//!   `--json` the output is exactly the kit's result value, as `spec/schema/` defines it.
//! * The lookup subcommands `lookup`, `search`, `describe`, `version` and `link` call the sans-IO lookup functions of
//!   the binding API, and the edit subcommands `channels` and `settings` call its six edit functions through one glue
//!   that the MCP `doc_*` tools share (ADR 0031). An edit never changes its input.
//! * The radio subcommands `ports`, `identify`, `read`, `write` and `capture decode` run through the public driver of
//!   `rigpack-io` on the radios the product declares ([`RadioEntry`], ADR 0020, ADR 0023). `identify` is the
//!   read-only identity read: no backup folder and no write path.
//! * `report` writes one support report file for a pack developer, from a radio file or from one read-only session
//!   with a radio (SPEC R13.12): no frame bytes, no secret, no private device-info value, no message text.
//! * `mcp` serves MCP on stdin and stdout (R14): read-only by default, with `--allow-write` also the write tier
//!   with plan tokens (`--backup-dir DIR` is an optional override of the default backup folder). [`mcp_with`] serves on byte streams the caller gives.
//! * A radio session is dry-run by default. A live write needs `--live`; its backup goes into
//!   `--backup-dir` or the product's default backup folder (ADR 0022). The shell builds no
//!   frame and runs no session loop of its own. Tests reach the transports only through the Rust API
//!   [`run_with`] and [`RadioIo`]; no option and no environment variable selects a fake.
//! * A product adds subcommands through [`Extension`], described with rigpack's own [`CommandSpec`] (ADR 0019).
//!   No `clap` type is public.
//!
//! Nothing is loaded at run time: no option, environment variable or file supplies a spec, a pack, a dictionary, an
//! allowlist or a gate rule. Packs come only from the product's compiled kit.

mod args;
mod backup_dir;
mod builtin;
mod capture_cmd;
pub use capture_cmd::{
    export_bytes as capture_export_bytes, import_bytes as capture_import_bytes, CaptureFileError,
};
mod convert_cmd;
mod edit_cmd;
mod export_cmd;
mod import_cmd;
mod inspect;
mod link_api;
mod lookup_cmd;
mod mcp;
mod mcp_write;
mod progress;
mod radio;
mod radio_files;
mod radio_read;
mod radio_restore;
mod radio_write;
mod report;
mod schema_cmd;
mod secret;
mod seed;
mod util;
mod verify;

use std::io::Write;
use std::process::ExitCode;

use rigpack_codec::Kit;

pub use args::{ArgKind, ArgSpec, CommandSpec, ValueType, Values, REST};
pub use link_api::{classify_ports, link_settings};
pub use mcp::{McpFixed, McpTier};
pub use radio::{PacketMaker, RadioEntry, RadioIo, StreamMaker};
pub use secret::{EnvError, SecretIo};

/// Success.
pub const OK: u8 = 0;
/// A file is not recognised or not readable, or a check or diff result says so (a failed check, a difference).
pub const FAILED: u8 = 1;
/// A usage error, or a subcommand that does not exist yet.
pub const NOT_IMPLEMENTED: u8 = 2;
/// A write whose read-back differs from what was written.
pub const WRITTEN_DIFFERENT: u8 = 3;
/// A gate, an identity check or a missing live precondition refused; nothing outside the read allowlist was sent.
pub const REFUSED: u8 = 4;

/// What a product adds to the built-in subcommands: a subcommand of its own or of one of its packs.
///
/// The description is rigpack's own ([`CommandSpec`]), so an implementation does not depend on the command line
/// parser. The name must differ from every built-in name and from every other extension of the product; [`run`]
/// refuses the product otherwise, before it parses any argument.
pub trait Extension: Sync {
    /// The name, the help and the arguments of the subcommand.
    fn command(&self) -> &CommandSpec;
    /// Run the subcommand and return its exit code.
    fn run(&self, call: &mut Call) -> u8;
    /// The tier of the subcommand as an MCP tool, or `None` (the default) when it is not offered over MCP. The tool's
    /// name is the command name and its closed input schema is generated from the [`CommandSpec`]. A
    /// [`McpTier::Write`] tool must declare the flag `live` and the option `backup-dir` (optional for the user); a [`McpTier::ReadOnly`] tool
    /// must declare neither (ADR 0021).
    fn mcp_tier(&self) -> Option<McpTier> {
        None
    }
    /// Arguments of the command that the MCP tool leaves out, each with a fixed value (ADR 0060). The default is
    /// empty. The tool's schema has no property for them (and they are not in `required`); a call that names one is
    /// refused as an unknown argument; a call runs the command with the fixed values, in the dry run and the live run
    /// of a write-tier tool alike. The command line is not changed. The MCP server refuses to serve a product that
    /// fixes a name that is not an argument of the command, fixes a name twice, gives a value of the wrong form (a
    /// [`McpFixed::Flag`] for a flag, [`McpFixed::Texts`] only for a repeatable argument, [`McpFixed::Text`]
    /// otherwise), or fixes `live` or `backup-dir` on a [`McpTier::Write`] tool.
    fn mcp_fixed(&self) -> Vec<(&'static str, McpFixed)> {
        Vec::new()
    }
    /// Whether the subcommand opens a radio and takes Ctrl-C (SPEC R13.14, ADR 0054). The default is `false`: the
    /// command is run through [`Extension::run`] and Ctrl-C ends it at once. With `true`, [`main`] installs the
    /// interrupt handle and the dispatch runs [`Extension::run_radio`]. Ctrl-C then takes effect only at a progress
    /// point of an interruptible driver entry (identify, read, write, restore, live set): a command that ignores the
    /// handle cannot be stopped with Ctrl-C.
    fn opens_radio(&self) -> bool {
        false
    }
    /// Run a subcommand that [`Extension::opens_radio`] declares, with the [`RadioIo`] of the run. The default calls
    /// [`Extension::run`]. `io.interrupt` can be `None` (the MCP server and tests install no handle): the command
    /// then uses the driver entry without a handle.
    fn run_radio(&self, call: &mut Call, io: &mut RadioIo) -> u8 {
        let _ = io;
        self.run(call)
    }
}

/// What an extension gets: the kit, the global `--json` flag, its parsed values and the two output streams.
pub struct Call<'a> {
    pub kit: &'a Kit,
    /// The global `--json` flag.
    pub json: bool,
    pub values: &'a Values,
    /// Results go here.
    pub out: &'a mut dyn Write,
    /// Diagnostics go here.
    pub err: &'a mut dyn Write,
}

/// A product, built at compile time.
pub struct Product {
    /// The binary name, shown in the usage text.
    pub name: &'static str,
    /// The version text that `--version` prints after the name.
    pub version: &'static str,
    /// One line about the product, the head of `--help`.
    pub about: &'static str,
    /// The product's packs.
    pub kit: &'static Kit,
    /// The subcommands of the product and of its packs.
    pub extensions: &'static [&'static dyn Extension],
    /// The radios of the product, one entry per compiled pack type that has a driver.
    pub radios: &'static [RadioEntry],
}

/// The kit of `kit` with the operating system's secure seed source for the fresh seeds of masked fields (ADR 0033 WP5),
/// unless the kit has a source of its own. One kit is made per product kit, for the life of the process.
fn seeded_kit(kit: &'static Kit) -> &'static Kit {
    static MADE: std::sync::Mutex<Vec<(usize, &'static Kit)>> = std::sync::Mutex::new(Vec::new());
    let key = std::ptr::from_ref(kit) as usize;
    let mut made = MADE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, k)) = made.iter().find(|(p, _)| *p == key) {
        return k;
    }
    let seeded: &'static Kit = Box::leak(Box::new(kit.with_default_seed_source(&seed::OS_SEEDS)));
    made.push((key, seeded));
    seeded
}

/// The product with its kit seeded (see [`seeded_kit`]): what the subcommands and the MCP tools run on.
fn seeded(product: &Product) -> Product {
    Product {
        name: product.name,
        version: product.version,
        about: product.about,
        kit: seeded_kit(product.kit),
        extensions: product.extensions,
        radios: product.radios,
    }
}

/// Run the command line `args` (the first element is the program name) of `product` on the system transports:
/// results go to `out`, diagnostics to `err`. Returns the exit code. Never exits the process.
pub fn run(product: &Product, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    run_with(product, args, &mut RadioIo::system(), out, err)
}

/// [`run`] over the transports `io` supplies: the Rust API a test uses to put fake radios behind the shell.
pub fn run_with(
    product: &Product,
    args: &[String],
    io: &mut RadioIo,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    builtin::run(&seeded(product), args, io, out, err, None)
}

/// Serve the `mcp` subcommand of `args` (the first element is the program name, then `mcp` and its flags) on the byte
/// streams `input` and `output`, with the tools running on `io` on the calling thread (ADR 0021). Returns when the
/// input closes: [`OK`], or the exit code of the refusal (a usage error is [`NOT_IMPLEMENTED`], before anything is read).
/// A test drives a full session in process and puts fake radios behind it; no option selects a transport.
pub fn mcp_with(
    product: &Product,
    args: &[String],
    io: &mut RadioIo,
    input: Box<dyn std::io::Read + Send>,
    output: Box<dyn std::io::Write + Send>,
    err: &mut dyn Write,
) -> u8 {
    builtin::run(
        &seeded(product),
        args,
        io,
        &mut std::io::sink(),
        err,
        Some((input, output)),
    )
}

/// Whether `args` name a command that Ctrl-C interrupts: `identify`, `read`, `write`, `restore`, `report` or an
/// extension of `product` that declares [`Extension::opens_radio`]. The subcommand is the first argument after the
/// program name that does not start with a hyphen, so the global `--json` may stand before it. Every other
/// subcommand (and the `mcp` server) keeps the default Ctrl-C behavior of the process.
pub(crate) fn takes_ctrl_c(product: &Product, args: &[String]) -> bool {
    let Some(name) = args
        .iter()
        .skip(1)
        .map(String::as_str)
        .find(|a| !a.starts_with('-'))
    else {
        return false;
    };
    matches!(name, "identify" | "read" | "write" | "restore" | "report")
        || product
            .extensions
            .iter()
            .any(|e| e.command().name == name && e.opens_radio())
}

/// Put the Ctrl-C `flag` behind the interrupt handle of `io` for the commands of [`takes_ctrl_c`]; `false` and no
/// handle for any other command. The handle only reads the flag: what an interrupt does is the session core's rule.
pub(crate) fn install_ctrl_c(
    product: &Product,
    io: &mut RadioIo,
    args: &[String],
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> bool {
    if !takes_ctrl_c(product, args) {
        return false;
    }
    io.set_interrupt(Box::new(move || {
        flag.load(std::sync::atomic::Ordering::SeqCst)
    }));
    true
}

/// Raise `flag` when the process receives Ctrl-C (tokio's signal support, on a thread of its own). A failure to
/// install the handler leaves the default behavior.
fn watch_ctrl_c(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let spawned = std::thread::Builder::new()
        .name("ctrl-c".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
            else {
                return;
            };
            runtime.block_on(async {
                while tokio::signal::ctrl_c().await.is_ok() {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            });
        });
    drop(spawned);
}

/// Run the process arguments of `product` on the real stdout and stderr.
pub fn main(product: &Product) -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut io = RadioIo::system();
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if install_ctrl_c(product, &mut io, &args, flag.clone()) {
        watch_ctrl_c(flag);
    }
    let code = run_with(
        product,
        &args,
        &mut io,
        &mut std::io::stdout(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod secret_tests;
#[cfg(test)]
mod tests;
