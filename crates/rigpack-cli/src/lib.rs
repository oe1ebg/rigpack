//! `rigpack-cli`: the command line shell of rigpack (SPEC R13), as a library. A product (a binary crate that lists
//! its packs) builds one static [`Product`] and calls [`main`], or [`run`] in a test.
//!
//! * The file subcommands `detect`, `check`, `info`, `dump`, `diff`, `export`, `import` and `convert` call the
//!   operations of `rigpack-codec` on the product's compiled [`Kit`]. Without `--json` they print text. With
//!   `--json` the output is exactly the kit's result value, as `spec/schema/` defines it.
//! * The radio subcommands `ports`, `read`, `write` and `capture decode` run through the public driver of
//!   `rigpack-io` on the radios the product declares ([`RadioEntry`], ADR 0020). `identify` and `mcp` are parsed and
//!   return [`NOT_IMPLEMENTED`]: `identify` waits for a driver identity read.
//! * A radio session is dry-run by default. A live write needs `--live` and `--backup-dir`. The shell builds no
//!   frame and runs no session loop of its own. Tests reach the transports only through the Rust API
//!   [`run_with`] and [`RadioIo`]; no option and no environment variable selects a fake.
//! * A product adds subcommands through [`Extension`], described with rigpack's own [`CommandSpec`] (ADR 0019).
//!   No `clap` type is public.
//!
//! Nothing is loaded at run time: no option, environment variable or file supplies a spec, a pack, a dictionary, an
//! allowlist or a gate rule. Packs come only from the product's compiled kit.

mod args;
mod builtin;
mod capture_cmd;
mod convert_cmd;
mod export_cmd;
mod import_cmd;
mod inspect;
mod progress;
mod radio;
mod radio_write;
mod util;
mod verify;

use std::io::Write;
use std::process::ExitCode;

use rigpack_codec::Kit;

pub use args::{ArgKind, ArgSpec, CommandSpec, ValueType, Values, REST};
pub use radio::{PacketMaker, RadioEntry, RadioIo, StreamMaker};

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
    builtin::run(product, args, io, out, err)
}

/// Run the process arguments of `product` on the real stdout and stderr.
pub fn main(product: &Product) -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let code = run(
        product,
        &args,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod tests;
