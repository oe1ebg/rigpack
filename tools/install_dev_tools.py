#!/usr/bin/env python3
"""Install the pinned developer tools of tools/build_deps.json (entries of kind `cargo-install`), locally and in CI.

    uv run tools/install_dev_tools.py           install what is missing or at another version
    uv run tools/install_dev_tools.py --check   exit 1 if a tool is missing or incompatible, install nothing
    uv run tools/install_dev_tools.py --exact   install the exact pins even over a compatible local version (CI)
    uv run tools/install_dev_tools.py --only wasm_pack pnpm   handle just these entries of build_deps.json (CI jobs that need a few)
    uv run tools/install_dev_tools.py --llvm-env print `export LLVM_COV=... LLVM_PROFDATA=...` when needed (see below)

For each tool: `rustup component add` of its components, then `cargo install --locked <crate> --version <pin>` unless
`cargo <subcommand> --version` already reports the pinned version. Without rustup (a Rust from a package manager), the
rustup components are skipped. When the active rustc's sysroot has no `llvm-cov` (a package-manager Rust, also when a
rustup is installed next to it), cargo-llvm-cov uses an `llvm-cov`/`llvm-profdata` whose LLVM major version equals
rustc's (e.g. Homebrew's `llvm`); `--llvm-env` prints the variables that point it there (tools/ci.sh uses it).
"""
import os
import shutil
import argparse
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEPS = json.loads((ROOT / 'tools' / 'build_deps.json').read_text(encoding='utf-8'))


KINDS = ('cargo-install', 'npm-global')


def exe(name):
    """The program to start for `name`: on Windows npm, pnpm and the like are `.cmd` files that CreateProcess finds only
    by their full path, so resolve through PATH (PATHEXT included) and fall back to the bare name."""
    return shutil.which(name) or name


def tools(deps=DEPS):
    return {k: v for k, v in sorted(deps.items()) if not k.startswith('_') and v.get('kind') in KINDS}


def npm_version(package, run=subprocess.run):
    """The version `<package> --version` reports, or None."""
    try:
        r = run([exe(package), '--version'], capture_output=True, text=True, encoding='utf-8', cwd=ROOT)
    except OSError:
        return None
    m = re.search(r'(\d+\.\d+\.\d+)', r.stdout) if r.returncode == 0 else None
    return m.group(1) if m else None


def installed_version(crate, run=subprocess.run):
    """The version `cargo <sub> --version` reports for a `cargo-<sub>` crate (`<crate> --version` for any other), or None."""
    cmd = ['cargo', crate[len('cargo-'):], '--version'] if crate.startswith('cargo-') else [exe(crate), '--version']
    try:
        r = run(cmd, capture_output=True, text=True, encoding='utf-8', cwd=ROOT)
    except OSError:
        return None
    if r.returncode != 0:
        return None
    m = re.search(r'(\d+\.\d+\.\d+)', r.stdout)
    return m.group(1) if m else None


def llvm_major(text):
    m = re.search(r'LLVM version:? (\d+)', text) or re.search(r'LLVM version (\d+)', text)
    return m.group(1) if m else None


def sysroot_has_llvm_cov(run=subprocess.run):
    """True when the active rustc ships llvm-tools (`<sysroot>/lib/rustlib/<target>/bin/llvm-cov`). A rustup on PATH is not
    enough: the active rustc can still be a package manager's, and cargo-llvm-cov would then wait for an install prompt."""
    try:
        sysroot = run(['rustc', '--print', 'sysroot'], capture_output=True, text=True, encoding='utf-8').stdout.strip()
    except OSError:
        return False
    return bool(sysroot) and any(pathlib.Path(sysroot).glob('lib/rustlib/*/bin/llvm-cov'))


def llvm_env(run=subprocess.run, candidates=None):
    """The LLVM_COV/LLVM_PROFDATA a Rust without llvm-tools needs, or {} (llvm-tools present, variables set, or nothing
    found)."""
    if os.environ.get('LLVM_COV') or sysroot_has_llvm_cov(run):
        return {}
    try:
        rust = llvm_major(run(['rustc', '-vV'], capture_output=True, text=True, encoding='utf-8').stdout)
    except OSError:
        return {}
    dirs = candidates if candidates is not None else ['/opt/homebrew/opt/llvm/bin', '/usr/local/opt/llvm/bin',
                                                      '/usr/lib/llvm-%s/bin' % rust]
    for d in dirs:
        cov, prof = pathlib.Path(d) / 'llvm-cov', pathlib.Path(d) / 'llvm-profdata'
        if cov.is_file() and prof.is_file():
            try:
                have = llvm_major(run([str(cov), '--version'], capture_output=True, text=True, encoding='utf-8').stdout)
            except OSError:
                continue
            if have == rust:
                return {'LLVM_COV': str(cov), 'LLVM_PROFDATA': str(prof)}
    return {}


def compatible(have, pinned):
    """A local version another way installed (e.g. Homebrew) is accepted when its major version equals the pin's (its
    minor too for 0.x); CI installs the exact pin."""
    h, p = have.split('.'), pinned.split('.')
    return h[0] == p[0] and (p[0] != '0' or h[1] == p[1])


def add_rustup(t, run):
    """The rustup components and targets a tool needs (`rustup ... add` is idempotent)."""
    if shutil.which('rustup'):
        for c in t.get('rustup_components', []):
            run(['rustup', 'component', 'add', c], check=True, cwd=ROOT)
        for target in t.get('rustup_targets', []):
            run(['rustup', 'target', 'add', target], check=True, cwd=ROOT)
    elif t.get('rustup_components') or t.get('rustup_targets'):
        print('no rustup: skipping %s' % ', '.join(t.get('rustup_components', []) + t.get('rustup_targets', [])))


def main(argv=None, run=subprocess.run):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--check', action='store_true', help='report only; exit 1 if anything is missing or differs')
    ap.add_argument('--exact', action='store_true', help='install the exact pins even when a compatible version is present (CI)')
    ap.add_argument('--only', nargs='+', metavar='TOOL', help='keys of tools/build_deps.json to handle (default: all)')
    ap.add_argument('--llvm-env', action='store_true', help='print the LLVM_COV/LLVM_PROFDATA exports a Rust without llvm-tools needs')
    a = ap.parse_args(argv)
    if a.llvm_env:
        for k, v in llvm_env(run).items():
            print('export %s=%s' % (k, v))
        return 0
    wanted = tools()
    if a.only:
        unknown = [n for n in a.only if n not in wanted]
        if unknown:
            ap.error('unknown tool %s (known: %s)' % (', '.join(unknown), ', '.join(wanted)))
        wanted = {n: wanted[n] for n in a.only}
    bad = 0
    for name, t in wanted.items():
        npm = t['kind'] == 'npm-global'
        label = t['package'] if npm else t['crate']
        have = npm_version(t['package'], run) if npm else installed_version(t['crate'], run)
        if have == t['version']:
            if a.exact and not npm:
                add_rustup(t, run)  # CI restores cargo-installed binaries from a cache, not the toolchain's components
            print('%s %s: installed' % (label, have))
            continue
        if have and compatible(have, t['version']) and not a.exact:
            print('%s %s: installed, differs from the pin %s (accepted locally; CI uses the pin)' % (label, have, t['version']))
            continue
        if a.check:
            print('%s: have %s, pinned %s' % (label, have or 'nothing', t['version']))
            bad += 1
            continue
        if npm:
            run([exe('npm'), 'install', '-g', '%s@%s' % (t['package'], t['version'])], check=True, cwd=ROOT)
            print('%s %s: installed now' % (label, t['version']))
            continue
        add_rustup(t, run)
        run(['cargo', 'install', '--locked', t['crate'], '--version', t['version']], check=True, cwd=ROOT)
        print('%s %s: installed now' % (label, t['version']))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
