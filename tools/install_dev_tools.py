#!/usr/bin/env python3
"""Install the pinned developer tools of tools/build_deps.json (entries of kind `cargo-install`, `npm-global` or `release-binary`).

    uv run tools/install_dev_tools.py           install what is missing or at another version
    uv run tools/install_dev_tools.py --bin-dir DIR   the folder of release binaries (default .local/bin in the home folder; on Windows a
                                                folder under %LOCALAPPDATA%)
    uv run tools/install_dev_tools.py --only NAME     install only the named pinned tool (repeatable; a top-level key of
                                                build_deps.json, e.g. betterleaks); an unknown name exits 2
    uv run tools/install_dev_tools.py --llvm-env print `export LLVM_COV=... LLVM_PROFDATA=...` when needed (see below)

For each cargo tool: `rustup component add` of its components and `rustup target add` of its targets (always, also when
the tool is already installed: a restored cache brings the binary, not the toolchain parts), then
`cargo install --locked <crate> --version <pin>` unless `cargo <subcommand> --version` already reports the pinned
version. Without rustup (a Rust from a package manager), the
rustup components are skipped. When the active rustc's sysroot has no `llvm-cov` (a package-manager Rust, also when a
rustup is installed next to it), cargo-llvm-cov uses an `llvm-cov`/`llvm-profdata` whose LLVM major version equals
rustc's (e.g. Homebrew's `llvm`); `--llvm-env` prints the variables that point it there (tools/ci.sh uses it).

A `release-binary` tool is a prebuilt archive: the asset of the host platform is downloaded with the standard library, its
SHA-256 is checked before anything is extracted, and only the binary member (by its exact root name) is extracted into the
tool folder. A platform without an asset gets a message and the other tools go on. A download that times out or gets a 5xx
status is tried up to 3 times; every other error and a wrong checksum fail at once.
"""
import os
import shutil
import socket
import time
import argparse
import hashlib
import io
import json
import pathlib
import platform
import re
import stat
import subprocess
import sys
import tarfile
import urllib.error
import urllib.request
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEPS = json.loads((ROOT / 'tools' / 'build_deps.json').read_text(encoding='utf-8'))


KINDS = ('cargo-install', 'npm-global')

# the pauses between the tries of one download, in seconds; there is one try more than there are pauses
RETRY_PAUSES = (5, 15)


def release_binaries(deps=DEPS):
    return {k: v for k, v in sorted(deps.items()) if not k.startswith('_') and v.get('kind') == 'release-binary'}


def platform_key(system=None, machine=None):
    """`<os>-<arch>` of the host (linux, darwin, windows; x64, arm64), or None for another one."""
    system = (system or platform.system()).lower()
    machine = (machine or platform.machine()).lower()
    arch = {'x86_64': 'x64', 'amd64': 'x64', 'arm64': 'arm64', 'aarch64': 'arm64'}.get(machine)
    return '%s-%s' % (system, arch) if system in ('linux', 'darwin', 'windows') and arch else None


def default_bin_dir(system=None):
    if (system or platform.system()).lower() == 'windows':
        base = os.environ.get('LOCALAPPDATA') or str(pathlib.Path.home() / 'AppData' / 'Local')
        return pathlib.Path(base) / 'rigpack' / 'bin'
    return pathlib.Path.home() / '.local' / 'bin'


def is_transient(error):
    """True for a timeout or a 5xx answer, the only download errors that are tried again."""
    if isinstance(error, urllib.error.HTTPError):  # before URLError, its base class
        return 500 <= error.code < 600
    if isinstance(error, urllib.error.URLError):
        error = error.reason
    return isinstance(error, (TimeoutError, socket.timeout))  # two different classes before Python 3.10


def fetch_once(url):
    with urllib.request.urlopen(url, timeout=120) as r:  # noqa: S310 (a pinned https URL)
        return r.read()


def download(url):
    """The bytes at `url`. A transient error is tried again after each pause; the error of the last try is raised."""
    for pause in RETRY_PAUSES:
        try:
            return fetch_once(url)
        except OSError as e:
            if not is_transient(e):
                raise
            print('download failed (%s), next try in %d s' % (e, pause), file=sys.stderr)
            time.sleep(pause)
    return fetch_once(url)


def extract_member(data, asset, member):
    """The bytes of the archive member `member` (an exact root name), or None. Nothing else is extracted."""
    if asset.endswith('.zip'):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            return z.read(member) if member in z.namelist() else None
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as t:
        for m in t.getmembers():
            if m.name in (member, './' + member) and m.isfile():
                f = t.extractfile(m)
                return f.read() if f else None
    return None


def binary_version(path, run=subprocess.run):
    try:
        r = run([str(path), '--version'], capture_output=True, text=True, encoding='utf-8', cwd=ROOT)
    except OSError:
        return None
    m = re.search(r'(\d+\.\d+\.\d+)', r.stdout) if r.returncode == 0 else None
    return m.group(1) if m else None


def install_release_binary(name, t, bin_dir, run=subprocess.run, fetch=download, key=None):
    """Install one release-binary tool. Returns 0, or 1 on a hash mismatch or a missing member."""
    key = key if key is not None else platform_key()
    entry = t.get('assets', {}).get(key) if key else None
    if not entry:
        print('%s %s: no release asset for this platform (%s), skipped' % (name, t['version'], key or 'unsupported'))
        return 0
    binary = t['binary'] + ('.exe' if key.startswith('windows') else '')
    target = pathlib.Path(bin_dir) / binary
    have = binary_version(target, run) if target.is_file() else binary_version(exe(t['binary']), run)
    if have == t['version']:
        print('%s %s: installed' % (name, have))
        return 0
    data = fetch(t['url_pattern'].replace('<asset>', entry['asset']))
    got = hashlib.sha256(data).hexdigest()
    if got != entry['sha256']:
        print('%s: SHA-256 mismatch for %s (expected %s, got %s); nothing installed'
              % (name, entry['asset'], entry['sha256'], got), file=sys.stderr)
        return 1
    content = extract_member(data, entry['asset'], binary)
    if content is None:
        print('%s: %s has no member %s at its root; nothing installed' % (name, entry['asset'], binary), file=sys.stderr)
        return 1
    pathlib.Path(bin_dir).mkdir(parents=True, exist_ok=True)
    target.write_bytes(content)
    target.chmod(target.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    print('%s %s: installed now in %s' % (name, t['version'], bin_dir))
    if str(bin_dir) not in os.environ.get('PATH', '').split(os.pathsep):
        print('hint: %s is not on PATH; add it to use %s' % (bin_dir, t['binary']))
    return 0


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
    minor too for 0.x)."""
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


def main(argv=None, run=subprocess.run, fetch=None, key=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--llvm-env', action='store_true', help='print the LLVM_COV/LLVM_PROFDATA exports a Rust without llvm-tools needs')
    ap.add_argument('--bin-dir', default=None, help='folder for release binaries (default: .local/bin in the home folder)')
    ap.add_argument('--only', action='append', default=None, metavar='NAME',
                    help='install only this pinned tool (a top-level key of build_deps.json); repeatable')
    a = ap.parse_args(argv)
    if a.llvm_env:
        for k, v in llvm_env(run).items():
            print('export %s=%s' % (k, v))
        return 0
    only = None
    if a.only is not None:
        known = sorted(k for k, v in DEPS.items() if not k.startswith('_') and isinstance(v, dict))
        bad = [n for n in a.only if n not in known]
        if bad:
            print('unknown tool for --only: %s; known: %s' % (', '.join(bad), ', '.join(known)), file=sys.stderr)
            return 2
        only = set(a.only)
    for name, t in tools().items():
        if only is not None and name not in only:
            continue
        npm = t['kind'] == 'npm-global'
        label = t['package'] if npm else t['crate']
        if not npm:
            add_rustup(t, run)
        have = npm_version(t['package'], run) if npm else installed_version(t['crate'], run)
        if have == t['version']:
            print('%s %s: installed' % (label, have))
            continue
        if have and compatible(have, t['version']):
            print('%s %s: installed, differs from the pin %s (accepted)' % (label, have, t['version']))
            continue
        if npm:
            run([exe('npm'), 'install', '-g', '%s@%s' % (t['package'], t['version'])], check=True, cwd=ROOT)
            print('%s %s: installed now' % (label, t['version']))
            continue
        run(['cargo', 'install', '--locked', t['crate'], '--version', t['version']], check=True, cwd=ROOT)
        print('%s %s: installed now' % (label, t['version']))
    status = 0
    bin_dir = pathlib.Path(a.bin_dir) if a.bin_dir else default_bin_dir()
    for name, t in release_binaries().items():
        if only is not None and name not in only:
            continue
        status |= install_release_binary(name, t, bin_dir, run, fetch or download, key)
    return status


if __name__ == '__main__':
    sys.exit(main())
