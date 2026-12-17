import hashlib
import importlib.util
import io
import json
import pathlib
import socket
import subprocess
import tarfile
import urllib.error
import zipfile

import pytest

SPEC = importlib.util.spec_from_file_location(
    'install_dev_tools', pathlib.Path(__file__).resolve().parents[1] / 'install_dev_tools.py')
idt = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(idt)


@pytest.fixture(autouse=True)
def no_tools_on_path(monkeypatch):
    """Tests see a PATH without any tool (no rustup, bare program names) unless they set one."""
    monkeypatch.setattr(idt.shutil, 'which', lambda name: None)


@pytest.fixture(autouse=True)
def no_release_binaries(monkeypatch):
    """The cargo and npm tests see no release-binary tool: nothing is downloaded and the user's tool folder is not read."""
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {})


class Runner:
    """Records commands; `cargo llvm-cov --version` answers with `version` (None: not installed)."""

    def __init__(self, version):
        self.version = version
        self.calls = []

    def __call__(self, cmd, **kw):
        self.calls.append(cmd)
        pins = {t.get('crate') or t['package']: t['version'] for t in idt.tools().values()}
        if cmd[-1] == '--version' and cmd[0] in ('cargo', 'pnpm', 'wasm-pack'):
            if self.version is None:
                return subprocess.CompletedProcess(cmd, 101, '', 'no such command')
            name = cmd[0] if cmd[0] != 'cargo' else 'cargo-' + cmd[1]
            version = self.version if name == 'cargo-llvm-cov' else pins[name]
            return subprocess.CompletedProcess(cmd, 0, '%s %s\n' % (name, version), '')
        return subprocess.CompletedProcess(cmd, 0, '', '')


def pinned():
    return idt.tools()['cargo_llvm_cov']['version']


def test_the_coverage_tool_is_pinned_as_a_cargo_install_entry():
    t = idt.tools()
    assert list(t) == ['cargo_deny', 'cargo_llvm_cov', 'pnpm', 'wasm_pack']
    assert t['wasm_pack']['rustup_targets'] == ['wasm32-unknown-unknown']
    assert t['pnpm']['kind'] == 'npm-global'
    assert t['cargo_deny']['crate'] == 'cargo-deny'
    assert t['cargo_llvm_cov']['crate'] == 'cargo-llvm-cov'
    assert t['cargo_llvm_cov']['rustup_components'] == ['llvm-tools-preview']


def test_installs_component_and_pinned_version_when_missing(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(None)
    assert idt.main([], run=r) == 0
    assert ['rustup', 'component', 'add', 'llvm-tools-preview'] in r.calls
    assert ['cargo', 'install', '--locked', 'cargo-llvm-cov', '--version', pinned()] in r.calls


def test_reinstalls_another_version_and_leaves_the_pinned_one_alone():
    r = Runner('0.0.1')
    assert idt.main([], run=r) == 0
    assert any(c[:2] == ['cargo', 'install'] for c in r.calls)
    r = Runner(pinned())
    assert idt.main([], run=r) == 0
    assert not any(c[:2] == ['cargo', 'install'] or c[0] == 'rustup' for c in r.calls)


def test_a_missing_cargo_counts_as_not_installed():
    def no_cargo(cmd, **kw):
        raise OSError('cargo not found')
    assert idt.installed_version('cargo-llvm-cov', no_cargo) is None


def test_without_rustup_the_component_is_skipped(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: None)
    r = Runner(None)
    assert idt.main([], run=r) == 0
    assert not any(c[0] == 'rustup' for c in r.calls)
    assert any(c[:2] == ['cargo', 'install'] for c in r.calls)


def test_llvm_env_finds_an_llvm_of_rustcs_major_version(tmp_path, monkeypatch):
    monkeypatch.delenv('LLVM_COV', raising=False)
    good, other = tmp_path / 'good', tmp_path / 'other'
    for d in (good, other):
        d.mkdir()
        for n in ('llvm-cov', 'llvm-profdata'):
            (d / n).write_text('', encoding='utf-8')

    bare, tooled = tmp_path / 'bare', tmp_path / 'tooled'
    bare.mkdir()
    (tooled / 'lib' / 'rustlib' / 'aarch64-apple-darwin' / 'bin').mkdir(parents=True)
    (tooled / 'lib' / 'rustlib' / 'aarch64-apple-darwin' / 'bin' / 'llvm-cov').write_text('', encoding='utf-8')

    def runner(sysroot):
        def run(cmd, **kw):
            if cmd[:3] == ['rustc', '--print', 'sysroot']:
                return subprocess.CompletedProcess(cmd, 0, '%s\n' % sysroot, '')
            if cmd[0] == 'rustc':
                return subprocess.CompletedProcess(cmd, 0, 'rustc 1.99.1\nLLVM version: 23.1.3\n', '')
            major = '23' if str(good) in cmd[0] else '22'
            return subprocess.CompletedProcess(cmd, 0, 'Homebrew LLVM version %s.1.5\n' % major, '')
        return run

    env = idt.llvm_env(runner(bare), candidates=[str(other), str(good)])
    assert env == {'LLVM_COV': str(good / 'llvm-cov'), 'LLVM_PROFDATA': str(good / 'llvm-profdata')}
    assert idt.llvm_env(runner(tooled), candidates=[str(good)]) == {}
    assert idt.llvm_env(runner(bare), candidates=[str(other)]) == {}


def test_a_rustc_that_cannot_run_has_no_llvm_cov():
    def run(cmd, **kw):
        raise OSError('no rustc')
    assert idt.sysroot_has_llvm_cov(run) is False


def test_npm_global_tools_install_with_npm_and_wasm_pack_adds_its_target(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(None)
    assert idt.main([], run=r) == 0
    assert ['npm', 'install', '-g', 'pnpm@%s' % idt.tools()['pnpm']['version']] in r.calls
    assert ['rustup', 'target', 'add', 'wasm32-unknown-unknown'] in r.calls


def test_rustup_parts_are_added_also_for_tools_that_are_already_installed(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(pinned())
    assert idt.main([], run=r) == 0
    assert ['rustup', 'target', 'add', 'wasm32-unknown-unknown'] in r.calls
    assert ['rustup', 'component', 'add', 'llvm-tools-preview'] in r.calls
    assert not any(c[:2] == ['cargo', 'install'] or c[0] == 'npm' for c in r.calls)


def test_each_rustup_part_is_added_once_when_the_tools_are_missing(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(None)
    assert idt.main([], run=r) == 0
    rustup = [c for c in r.calls if c[0] == 'rustup']
    assert len(rustup) == len({tuple(c) for c in rustup})
    assert ['cargo', 'install', '--locked', 'cargo-llvm-cov', '--version', pinned()] in r.calls


def test_only_adds_the_rustup_parts_of_the_named_tool(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(pinned())
    assert idt.main(['--only', 'wasm_pack'], run=r) == 0
    assert [c for c in r.calls if c[0] == 'rustup'] == [['rustup', 'target', 'add', 'wasm32-unknown-unknown']]


def test_a_compatible_local_version_is_accepted(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    assert idt.compatible('12.18.0', '12.15.0') and idt.compatible('0.15.1', '0.15.0')
    assert not idt.compatible('0.16.0', '0.15.0') and not idt.compatible('13.0.0', '12.15.0')
    pinned = idt.tools()['cargo_llvm_cov']['version']
    near = '.'.join(pinned.split('.')[:2] + ['999'])
    r = Runner(near)
    assert idt.main([], run=r) == 0
    assert not any(c[:3] == ['cargo', 'install', '--locked'] and 'cargo-llvm-cov' in c for c in r.calls)


def test_every_pinned_dev_tool_is_listed_in_the_development_docs():
    doc = (idt.ROOT / 'docs' / 'DEVELOPMENT.md').read_text(encoding='utf-8')
    for t in idt.tools().values():
        name = t.get('crate') or t['package']
        row = next((line for line in doc.splitlines() if line.startswith('| %s |' % name)), None)
        assert row is not None, name
        assert '| %s |' % t['version'] in row, (name, t['version'])


# ---- release-binary kind --------------------------------------------------------------------------------------------

REAL = json.loads((pathlib.Path(idt.__file__).parent / 'build_deps.json').read_text(encoding='utf-8'))


def test_the_betterleaks_pin_has_the_five_assets_and_hashes():
    t = REAL['betterleaks']
    base = 'https://github.com/betterleaks/betterleaks/releases/download/v1.10.1/'
    assert t['kind'] == 'release-binary' and t['version'] == '1.10.1' and t['doc']
    assert t['url_pattern'] == base + '<asset>'
    assets = {k: (v['asset'], v['sha256']) for k, v in t['assets'].items()}
    assert assets == {
        'linux-x64': ('betterleaks_1.10.1_linux_x64.tar.gz', 'c174b42d7aa60caf58c0c3e555c0e4bed01fe6b0d99a412bce777b5af4ce913e'),
        'linux-arm64': ('betterleaks_1.10.1_linux_arm64.tar.gz', '62a63199f9f61a6b5e5a6f58f048493db20fbc8c770014f4d903a4d97886e1bf'),
        'darwin-x64': ('betterleaks_1.10.1_darwin_x64.tar.gz', '1ae2e3885d161918d8ad2e911e205e73f0d9ffba52c85b38126586c52d355ef4'),
        'darwin-arm64': ('betterleaks_1.10.1_darwin_arm64.tar.gz', 'ca91eb3b006f15478411f235b5e2712fb15cea74f6701ebadc2364efe0af1403'),
        'windows-x64': ('betterleaks_1.10.1_windows_x64.zip', '53d4b37635a999992fb8e1d79f8215279315cbb3b4139314289b69407e79143d'),
    }
    assert [k for k, v in REAL.items() if not k.startswith('_') and v['kind'] == 'release-binary'] == ['betterleaks']
    assert 'betterleaks' not in idt.tools(REAL)


def targz(members):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode='w:gz') as t:
        for name, data in members.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return buf.getvalue()


def zipped(members):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w') as z:
        for name, data in members.items():
            z.writestr(name, data)
    return buf.getvalue()


def pin(archive, asset='betterleaks_1.10.1_linux_x64.tar.gz', key='linux-x64', sha=None):
    return {'kind': 'release-binary', 'binary': 'betterleaks', 'version': '1.10.1',
            'url_pattern': 'https://example.invalid/<asset>',
            'assets': {key: {'asset': asset, 'sha256': sha or hashlib.sha256(archive).hexdigest()}}}


def no_binary(cmd, **kw):
    raise OSError('not installed')


def test_installs_only_the_binary_member_executable(tmp_path, capsys, monkeypatch):
    monkeypatch.setenv('PATH', '')
    archive = targz({'LICENSE': b'l', 'README.md': b'r', 'betterleaks': b'#!/bin/sh\n', 'sub/betterleaks': b'evil'})
    urls = []
    out = tmp_path / 'bin'
    assert idt.install_release_binary('betterleaks', pin(archive), out, no_binary, lambda u: urls.append(u) or archive,
                                      'linux-x64') == 0
    assert urls == ['https://example.invalid/betterleaks_1.10.1_linux_x64.tar.gz']
    assert [p.name for p in out.iterdir()] == ['betterleaks']
    assert (out / 'betterleaks').read_bytes() == b'#!/bin/sh\n'
    assert (out / 'betterleaks').stat().st_mode & 0o111 or __import__('os').name == 'nt'
    assert 'not on PATH' in capsys.readouterr().out


def test_installs_from_a_zip_on_windows(tmp_path):
    archive = zipped({'LICENSE': b'l', 'betterleaks.exe': b'MZ'})
    p = pin(archive, 'betterleaks_1.10.1_windows_x64.zip', 'windows-x64')
    assert idt.install_release_binary('betterleaks', p, tmp_path, no_binary, lambda u: archive, 'windows-x64') == 0
    assert (tmp_path / 'betterleaks.exe').read_bytes() == b'MZ'


def test_a_hash_mismatch_installs_nothing_and_names_the_asset(tmp_path, capsys):
    archive = targz({'betterleaks': b'x'})
    out = tmp_path / 'bin'
    p = pin(archive, sha='0' * 64)
    assert idt.install_release_binary('betterleaks', p, out, no_binary, lambda u: archive, 'linux-x64') == 1
    err = capsys.readouterr().err
    assert 'betterleaks_1.10.1_linux_x64.tar.gz' in err and 'mismatch' in err
    assert not out.exists()


def test_a_missing_member_installs_nothing(tmp_path):
    archive = targz({'LICENSE': b'l'})
    assert idt.install_release_binary('betterleaks', pin(archive), tmp_path / 'b', no_binary, lambda u: archive, 'linux-x64') == 1
    assert not (tmp_path / 'b').exists()


def test_an_unsupported_platform_is_named_and_the_others_go_on(tmp_path, monkeypatch, capsys):
    calls = []
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {'betterleaks': pin(b'x')})
    monkeypatch.setattr(idt, 'platform_key', lambda *a: 'plan9-x64')
    r = Runner(None)
    assert idt.main(['--bin-dir', str(tmp_path)], run=r, fetch=lambda u: calls.append(u)) == 0
    out = capsys.readouterr().out
    assert 'plan9-x64' in out and calls == []
    assert any(c[:3] == ['cargo', 'install', '--locked'] for c in r.calls)


def test_an_installed_binary_at_the_pinned_version_is_not_downloaded(tmp_path):
    (tmp_path / 'betterleaks').write_bytes(b'x')

    def run(cmd, **kw):
        return subprocess.CompletedProcess(cmd, 0, 'betterleaks version 1.10.1\n', '')
    archive = targz({'betterleaks': b'new'})
    calls = []
    assert idt.install_release_binary('betterleaks', pin(archive), tmp_path, run, lambda u: calls.append(u), 'linux-x64') == 0
    assert calls == [] and (tmp_path / 'betterleaks').read_bytes() == b'x'


def test_main_returns_non_zero_on_a_mismatch(tmp_path, monkeypatch):
    archive = targz({'betterleaks': b'x'})
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {'betterleaks': pin(archive, sha='1' * 64)})
    monkeypatch.setattr(idt, 'platform_key', lambda *a: 'linux-x64')
    assert idt.main(['--bin-dir', str(tmp_path / 'o')], run=Runner(None), fetch=lambda u: archive) == 1
    assert not (tmp_path / 'o').exists()


def test_platform_keys_and_folders(monkeypatch):
    assert idt.platform_key('Darwin', 'arm64') == 'darwin-arm64'
    assert idt.platform_key('Linux', 'x86_64') == 'linux-x64'
    assert idt.platform_key('Windows', 'AMD64') == 'windows-x64'
    assert idt.platform_key('Linux', 'riscv64') is None and idt.platform_key('FreeBSD', 'x86_64') is None
    assert idt.default_bin_dir('Linux') == pathlib.Path.home() / '.local' / 'bin'
    monkeypatch.setenv('LOCALAPPDATA', str(pathlib.Path('base')))
    assert idt.default_bin_dir('Windows').parts[:1] == ('base',)


def test_only_a_release_binary_makes_no_cargo_or_npm_call(tmp_path, monkeypatch):
    archive = targz({'betterleaks': b'#!/bin/sh\n'})
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {'betterleaks': pin(archive)})
    monkeypatch.setattr(idt, 'platform_key', lambda *a: 'linux-x64')
    r = Runner(None)
    urls = []
    assert idt.main(['--only', 'betterleaks', '--bin-dir', str(tmp_path / 'o')], run=r,
                    fetch=lambda u: urls.append(u) or archive) == 0
    assert (tmp_path / 'o' / 'betterleaks').read_bytes() == b'#!/bin/sh\n'
    assert len(urls) == 1
    assert not any(c[0] in ('cargo', 'rustup', 'npm', 'pnpm', 'wasm-pack') for c in r.calls)


def test_only_a_cargo_tool_checks_just_that_tool(monkeypatch):
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {'betterleaks': pin(b'x')})
    r = Runner(None)
    assert idt.main(['--only', 'cargo_deny'], run=r, fetch=lambda u: pytest.fail('downloaded')) == 0
    assert r.calls and all(c[0] == 'cargo' for c in r.calls)
    assert all(any('deny' in part for part in c) for c in r.calls)
    assert ['cargo', 'install', '--locked', 'cargo-deny', '--version', idt.tools()['cargo_deny']['version']] in r.calls


def test_only_is_repeatable_and_takes_the_union(monkeypatch):
    r = Runner(None)
    assert idt.main(['--only', 'cargo_deny', '--only', 'pnpm'], run=r) == 0
    installs = [c for c in r.calls if 'install' in c]
    assert len(installs) == 2
    assert not any('llvm-cov' in c or 'wasm-pack' in c for c in r.calls)


def test_an_unknown_only_name_is_refused_with_exit_2(capsys):
    def boom(cmd, **kw):
        raise AssertionError('no command may run: %r' % (cmd,))
    for names in (['nosuchtool'], ['_doc'], ['cargo_deny', 'nosuchtool']):
        argv = [x for n in names for x in ('--only', n)]
        assert idt.main(argv, run=boom, fetch=lambda u: pytest.fail('downloaded')) == 2
        err = capsys.readouterr().err
        assert names[-1] in err
        for known in ('betterleaks', 'cargo_deny', 'cargo_llvm_cov', 'pnpm', 'wasm_pack'):
            assert known in err
        assert '_doc,' not in err and ', _doc' not in err.split('known:')[1]


def test_without_only_every_tool_is_processed(monkeypatch):
    r = Runner(None)
    assert idt.main([], run=r) == 0
    installed = [c for c in r.calls if 'install' in c]
    assert len(installed) == 4


# ---- the retry of the default download ------------------------------------------------------------------------------
# `urlopen` and `time.sleep` are fakes: no test opens a connection or waits.


class Response:
    """What the fake `urlopen` returns: `read` gives the bytes, or raises the exception given instead."""

    def __init__(self, body):
        self.body = body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def read(self):
        if isinstance(self.body, BaseException):
            raise self.body
        return self.body


class Net:
    """One outcome per try: bytes (good), ('read', error) raised while reading, or an error raised by `urlopen`."""

    def __init__(self, monkeypatch, *outcomes):
        self.outcomes = list(outcomes)
        self.timeouts = []
        self.pauses = []
        monkeypatch.setattr(idt.urllib.request, 'urlopen', self.urlopen)
        monkeypatch.setattr(idt.time, 'sleep', self.pauses.append)

    def urlopen(self, url, timeout=None):
        self.timeouts.append(timeout)
        outcome = self.outcomes.pop(0)
        if isinstance(outcome, BaseException):
            raise outcome
        return Response(outcome[1] if isinstance(outcome, tuple) else outcome)


def http_error(code):
    return urllib.error.HTTPError('https://example.invalid/a', code, 'status %d' % code, {}, None)


URL = 'https://example.invalid/a'

TRANSIENT = {
    'timeout while reading': lambda: ('read', TimeoutError('slow')),
    'socket timeout while reading': lambda: ('read', socket.timeout('slow')),
    'timeout of urlopen': lambda: TimeoutError('slow'),
    'URLError of a timeout': lambda: urllib.error.URLError(TimeoutError('slow')),
    'status 500': lambda: http_error(500),
    'status 502': lambda: http_error(502),
    'status 503': lambda: http_error(503),
    'status 504': lambda: http_error(504),
}


def assert_tries(net, tries):
    assert net.timeouts == [120] * tries
    assert len(net.pauses) == tries - 1
    assert all(p > 0 for p in net.pauses) and sum(net.pauses) <= 30


@pytest.mark.parametrize('failure', TRANSIENT.values(), ids=TRANSIENT.keys())
@pytest.mark.parametrize('failures', [1, 2])
def test_a_download_is_tried_again_after_a_timeout_or_a_server_error(monkeypatch, failure, failures):
    net = Net(monkeypatch, *[failure() for _ in range(failures)], b'complete')
    assert idt.download(URL) == b'complete'
    assert_tries(net, failures + 1)


def test_a_good_download_makes_one_try_and_no_pause(monkeypatch):
    net = Net(monkeypatch, b'complete')
    assert idt.download(URL) == b'complete'
    assert_tries(net, 1)


@pytest.mark.parametrize('failure', TRANSIENT.values(), ids=TRANSIENT.keys())
def test_a_download_that_fails_at_every_try_raises_the_last_error(monkeypatch, failure):
    outcomes = [failure() for _ in range(3)]
    last = outcomes[-1][1] if isinstance(outcomes[-1], tuple) else outcomes[-1]
    net = Net(monkeypatch, *outcomes)
    with pytest.raises(OSError) as raised:
        idt.download(URL)
    assert raised.value is last
    assert_tries(net, 3)


def test_main_fails_and_installs_nothing_when_every_try_fails(tmp_path, monkeypatch):
    monkeypatch.setattr(idt, 'release_binaries', lambda deps=None: {'betterleaks': pin(b'x')})
    monkeypatch.setattr(idt, 'platform_key', lambda *a: 'linux-x64')
    net = Net(monkeypatch, http_error(503), TimeoutError('slow'), http_error(502))
    out = tmp_path / 'o'
    # the error leaves `main`, so a run as a program ends with a non-zero exit code
    with pytest.raises(urllib.error.HTTPError):
        idt.main(['--only', 'betterleaks', '--bin-dir', str(out)], run=no_binary)
    assert_tries(net, 3)
    assert not (out / 'betterleaks').exists()


def test_a_wrong_checksum_is_not_downloaded_again(tmp_path, monkeypatch, capsys):
    archive = targz({'betterleaks': b'x'})
    net = Net(monkeypatch, archive)
    out = tmp_path / 'bin'
    p = pin(archive, sha='0' * 64)
    assert idt.install_release_binary('betterleaks', p, out, no_binary, key='linux-x64') == 1
    assert_tries(net, 1)
    err = capsys.readouterr().err
    assert 'betterleaks_1.10.1_linux_x64.tar.gz' in err and 'mismatch' in err
    assert not out.exists()


@pytest.mark.parametrize('error', [
    http_error(403),
    http_error(404),
    urllib.error.URLError(ConnectionRefusedError('refused')),
    urllib.error.URLError(socket.gaierror('name lookup failed')),
    ConnectionResetError('reset'),
], ids=['403', '404', 'refused', 'name lookup', 'reset'])
def test_another_error_fails_at_once(monkeypatch, error):
    net = Net(monkeypatch, error)
    with pytest.raises(OSError) as raised:
        idt.download(URL)
    assert raised.value is error
    assert_tries(net, 1)
