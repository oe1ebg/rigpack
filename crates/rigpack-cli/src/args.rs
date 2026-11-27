//! rigpack's own description of a subcommand: its name, its help and its arguments. A built-in subcommand and an
//! extension of a product are described the same way, and the description is mapped to `clap` here and nowhere
//! else, so no `clap` type is public (ADR 0019). The MCP shell can later reuse the description for tools that a
//! pack declares.

use std::collections::BTreeMap;

use clap::{Arg, ArgAction, Command};

/// What kind of argument it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// A switch without a value (`--strict`).
    Flag,
    /// A named value (`--out FILE`).
    Option,
    /// A value by position (`FILE`).
    Positional,
}

/// The type of an argument's value. The parser checks it before the subcommand runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    /// Any text.
    Text,
    /// A path of a file or a directory.
    Path,
    /// A whole number (possibly negative).
    Integer,
}

/// One argument of a subcommand.
#[derive(Debug, Clone, Copy)]
pub struct ArgSpec {
    /// The name. An option or a flag is given as `--name`.
    pub name: &'static str,
    /// A one-letter alias (`-o`) of an option or a flag.
    pub short: Option<char>,
    pub kind: ArgKind,
    /// The type of the value (ignored for a flag).
    pub value: ValueType,
    /// Must be given.
    pub required: bool,
    /// May be given more than once (a positional then takes one or more values).
    pub repeatable: bool,
    pub help: &'static str,
}

impl ArgSpec {
    /// A flag.
    pub const fn flag(name: &'static str, help: &'static str) -> Self {
        ArgSpec {
            name,
            short: None,
            kind: ArgKind::Flag,
            value: ValueType::Text,
            required: false,
            repeatable: false,
            help,
        }
    }

    /// An optional option with a value.
    pub const fn option(name: &'static str, value: ValueType, help: &'static str) -> Self {
        ArgSpec {
            name,
            short: None,
            kind: ArgKind::Option,
            value,
            required: false,
            repeatable: false,
            help,
        }
    }

    /// A required positional value.
    pub const fn positional(name: &'static str, value: ValueType, help: &'static str) -> Self {
        ArgSpec {
            name,
            short: None,
            kind: ArgKind::Positional,
            value,
            required: true,
            repeatable: false,
            help,
        }
    }

    /// The same argument, required.
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// The same argument, optional.
    pub const fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// The same argument, repeatable.
    pub const fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }

    /// The same argument with a one-letter alias.
    pub const fn short(mut self, c: char) -> Self {
        self.short = Some(c);
        self
    }
}

/// A subcommand: the name, the help and the arguments, in the order of the positionals.
#[derive(Debug, Clone, Copy)]
pub struct CommandSpec {
    pub name: &'static str,
    pub help: &'static str,
    pub args: &'static [ArgSpec],
    /// The subcommand takes any further words after its own arguments, unparsed (the stub subcommands).
    pub rest: bool,
}

/// The name of the unparsed further words of a subcommand with [`CommandSpec::rest`].
pub const REST: &str = "rest";

/// The names that the global options take: no argument may use them.
pub(crate) const RESERVED: &[&str] = &["json", "help", "version", REST];

/// The parsed values of one call, by argument name.
#[derive(Debug, Clone, Default)]
pub struct Values {
    flags: BTreeMap<String, bool>,
    values: BTreeMap<String, Vec<String>>,
}

impl Values {
    /// True when the flag was given.
    pub fn flag(&self, name: &str) -> bool {
        self.flags.get(name).copied().unwrap_or(false)
    }

    /// The first value of an option or a positional, if given.
    pub fn one(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .and_then(|v| v.first())
            .map(String::as_str)
    }

    /// Every value of an option or a positional, in the order given.
    pub fn many(&self, name: &str) -> &[String] {
        self.values.get(name).map(Vec::as_slice).unwrap_or_default()
    }
}

/// The reason a description cannot be used.
pub(crate) fn check_spec(c: &CommandSpec) -> Result<(), String> {
    let mut seen: Vec<&str> = Vec::new();
    for a in c.args {
        if RESERVED.contains(&a.name) || seen.contains(&a.name) {
            return Err(format!(
                "subcommand {}: the argument name {:?} is reserved or used twice",
                c.name, a.name
            ));
        }
        seen.push(a.name);
    }
    Ok(())
}

fn integer(s: &str) -> Result<String, String> {
    s.parse::<i64>()
        .map(|n| n.to_string())
        .map_err(|_| format!("{s:?} is not a whole number"))
}

fn arg(a: &ArgSpec) -> Arg {
    let mut x = Arg::new(a.name).help(a.help).required(a.required);
    match a.kind {
        ArgKind::Flag => {
            x = x.long(a.name).action(ArgAction::SetTrue).required(false);
        }
        ArgKind::Option => {
            x = x.long(a.name).action(if a.repeatable {
                ArgAction::Append
            } else {
                ArgAction::Set
            });
        }
        ArgKind::Positional => {
            if a.repeatable {
                x = x.num_args(1..);
            }
        }
    }
    if let Some(c) = a.short {
        x = x.short(c);
    }
    if a.kind != ArgKind::Flag && a.value == ValueType::Integer {
        x = x.value_parser(integer);
    }
    x
}

/// The `clap` command of a description.
pub(crate) fn command(c: &CommandSpec) -> Command {
    let mut cmd = Command::new(c.name).about(c.help);
    for a in c.args {
        cmd = cmd.arg(arg(a));
    }
    if c.rest {
        cmd = cmd.arg(
            Arg::new(REST)
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .help("Further arguments (not used yet)"),
        );
    }
    cmd
}

/// The values of a description out of the matches of its subcommand.
pub(crate) fn values(c: &CommandSpec, m: &clap::ArgMatches) -> Values {
    let mut v = Values::default();
    for a in c.args {
        if a.kind == ArgKind::Flag {
            v.flags.insert(a.name.to_owned(), m.get_flag(a.name));
        } else if let Some(many) = m.get_many::<String>(a.name) {
            v.values.insert(a.name.to_owned(), many.cloned().collect());
        }
    }
    v
}
