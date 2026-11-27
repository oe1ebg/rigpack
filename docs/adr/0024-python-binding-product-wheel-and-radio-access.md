# 0024. Python binding: a library over a product, the test product's wheel and radio access

**Status:** accepted (owner, 2026-11-27); the line that the 11 functions marked `available` are exported and the functions marked `planned` are absent is superseded in part by [ADR 0030](0030-ui-shell.md) for the six edit functions and by [ADR 0031](0031-binding-api-completion.md)
**Date:** 2026-11-25

## Context

SPEC R12 asks for a Python binding next to the CLI. The seed has one, a single crate with a `cdylib`, a pure-Python
package, the protocol machines as Python classes and a Python serial loop on pyserial. rigpack differs in three ways.
Products add packs at compile time, so the native module must be built by a product. A radio session runs on the one
public loop `rigpack_io::run_session` (SAFETY invariant 5), so a second loop in Python is not an option. The shell
already runs `ports`, `read` and `write` on that loop through `rigpack_cli::run_with` (ADR 0020), with the default backup
folder (ADR 0022).

## Decision drivers

- One session loop and no Python path that builds, receives or sends frame bytes (G3, R10).
- Nothing at run time supplies a pack, a spec, a dictionary, an allowlist or a gate rule (invariant 8).
- The test product proves the binding over both synthetic packs in CI, with no real port.
- `unsafe` is allowed only in the Python glue (AGENTS.md conventions).
- Few new dependencies.

## Considered options

1. **A. Results, not machines** (chosen): `ports`, `read` and `write` run in process as the product's commands through
   `rigpack_cli::run_with` and return their JSON results.
2. **B. The seed's machines plus a Python serial loop.** Rejected: Python would hold a second session loop, and gated
   frame values would have to cross into Python.
3. **C. A binding that opens transports itself.** Rejected: a third path to a radio next to the driver and the shell.
4. **Planned functions as stubs that raise `not implemented`.** Rejected: absent names say the truth; `hasattr` is false.

## Decision

- **Split.** `crates/rigpack-py` is a library over a `&'static rigpack_cli::Product` (`publish = false`). It holds the
  pyo3 functions, the conversions between Python data and JSON values and the exception classes. A product crate is a
  `cdylib` that declares one static `Product` and hands it to `rigpack_py::init` from its `#[pymodule]`.
  `products/testkit/py` is that crate for the test product: module `rigpack_testkit._testkit`, built with maturin into
  an abi3 wheel `rigpack-testkit`. It is never released.
- **Functions.** The 11 functions that `spec/dictionary/binding_api.json` marks `available`, under their names; required
  arguments are positional, optional ones keyword-only. `build` and `convert` take the dictionary's arguments, and
  `convert` also takes the base it needs (`template` or `model` with `params`). A result is plain Python data. Where the
  result holds a file the bytes are under `data`. Functions marked `planned` and the dictionary's `machines` are absent.
- **Errors.** One base class `RigpackError` and one subclass per `error_kinds` entry, each with a `kind`. A parse error
  has `offset` and `region`. A driver or transport error has `code` and `exit_code`. A panic becomes `InternalError`.
- **Radio access.** `ports()`, `read(radio, model, *, ...)` and `write(path, *, ...)` build their argument vector only
  from typed parameters and a fixed list of option names. `model` is a required positional str, passed as the one
  argument `--model=<value>`; each pack's `RadioEntry` maps it to the expected identity (owner decision of 5b). A nonzero exit raises: 2 `RequestError`; 3 and 4
  `DriverError`; 1 `TransportError` when nothing was opened, an I/O error occurred or the end carries no driver code,
  else `DriverError`. `read` needs the model code, which the shell's `read` requires, and an `out` file. `identify`
  follows after the identify change merged.
- **Fake radios.** The testkit crate has the off-by-default cargo feature `fake-radios`: a submodule `_fake` with the
  same three functions over recorded sessions and a data-base folder, returning the result with the number of opens
  and the frames the fakes received. `tools/ci.sh` turns it on. No environment variable or option selects a fake, and a
  wheel for use is built without it.
- **Safety of the glue.** Only the two binding crates set `unsafe_code = "deny"` (the macros of pyo3 expand to unsafe
  code). A unit test fails if another crate does, and scans the sources for environment reads, file reads of specs and
  any radio call that is not `rigpack_cli::run_with`.
- **Dependencies.** pyo3 `=0.30.1` (abi3-py39) and maturin 1.15.0, both approved by the owner for jayt and for this
  change. `rigpack-py` depends on `rigpack-cli`, so clap, rmcp and tokio are compiled into the wheel; a shared
  radio-operations crate is a possible follow-up.

## Consequences

- Good: one session loop; Python cannot send a frame; the live-write rules (dry run, live flag, backup, identity
  checks, read-back) are those of the shell.
- Good: the Python package is tiny; the tests cover the whole path through the built extension.
- Bad: the wheel is bigger than needed because of the shell's dependencies.
- Bad: Python cannot drive a radio step by step. The machines stay for the wasm binding.
- Bad: the radio calls report through exit codes of the shell; `identify` and a rate search are not available yet.
