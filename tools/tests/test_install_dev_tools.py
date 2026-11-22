import importlib.util
import pathlib
import subprocess

import pytest

SPEC = importlib.util.spec_from_file_location(
    'install_dev_tools', pathlib.Path(__file__).resolve().parents[1] / 'install_dev_tools.py')
idt = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(idt)


@pytest.fixture(autouse=True)
def no_tools_on_path(monkeypatch):
    """Tests see a PATH without any tool (no rustup, bare program names) unless they set one."""
    monkeypatch.setattr(idt.shutil, 'which', lambda name: None)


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


def test_check_mode_installs_nothing_and_fails_on_a_difference():
    r = Runner(None)
    assert idt.main(['--check'], run=r) == 1
    assert r.calls == [['cargo', 'deny', '--version'], ['cargo', 'llvm-cov', '--version'], ['pnpm', '--version'],
                       ['wasm-pack', '--version']]
    assert idt.main(['--check'], run=Runner(pinned())) == 0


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


def test_a_compatible_local_version_is_accepted_unless_exact(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    assert idt.compatible('12.18.0', '12.15.0') and idt.compatible('0.15.1', '0.15.0')
    assert not idt.compatible('0.16.0', '0.15.0') and not idt.compatible('13.0.0', '12.15.0')
    pinned = idt.tools()['cargo_llvm_cov']['version']
    near = '.'.join(pinned.split('.')[:2] + ['999'])
    r = Runner(near)
    assert idt.main([], run=r) == 0
    assert not any(c[:3] == ['cargo', 'install', '--locked'] and 'cargo-llvm-cov' in c for c in r.calls)
    r = Runner(near)
    assert idt.main(['--exact'], run=r) == 0
    assert ['cargo', 'install', '--locked', 'cargo-llvm-cov', '--version', pinned] in r.calls


def test_every_pinned_dev_tool_is_listed_in_the_development_docs():
    doc = (idt.ROOT / 'docs' / 'DEVELOPMENT.md').read_text(encoding='utf-8')
    for t in idt.tools().values():
        name = t.get('crate') or t['package']
        row = next((line for line in doc.splitlines() if line.startswith('| %s |' % name)), None)
        assert row is not None, name
        assert '| %s |' % t['version'] in row, (name, t['version'])


def test_only_handles_the_named_entries(monkeypatch):
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(None)
    assert idt.main(['--only', 'wasm_pack', 'pnpm'], run=r) == 0
    assert ['rustup', 'target', 'add', 'wasm32-unknown-unknown'] in r.calls
    assert ['npm', 'install', '-g', 'pnpm@%s' % idt.tools()['pnpm']['version']] in r.calls
    assert not any('cargo-llvm-cov' in c or 'cargo-deny' in c for c in r.calls)
    assert idt.main(['--check', '--only', 'wasm_pack'], run=Runner(None)) == 1


def test_only_refuses_an_unknown_entry():
    import pytest
    with pytest.raises(SystemExit):
        idt.main(['--only', 'no_such_tool'], run=Runner(None))


def test_exact_adds_the_rustup_target_even_when_the_binary_is_already_there(monkeypatch):
    # CI restores ~/.cargo/bin from a cache onto a fresh runner: the binary is current, the target is not installed
    monkeypatch.setattr(idt.shutil, 'which', lambda name: '/x/rustup' if name == 'rustup' else None)
    r = Runner(pinned())
    assert idt.main(['--exact', '--only', 'wasm_pack'], run=r) == 0
    assert ['rustup', 'target', 'add', 'wasm32-unknown-unknown'] in r.calls
    assert not any(c[:2] == ['cargo', 'install'] for c in r.calls)


def test_programs_are_resolved_through_path_so_windows_cmd_files_start(monkeypatch):
    found = {'npm': r'C:\\Program Files\\nodejs\\npm.cmd', 'pnpm': r'C:\\Users\\x\\pnpm.cmd'}
    monkeypatch.setattr(idt.shutil, 'which', lambda name: found.get(name))
    assert idt.exe('npm') == found['npm']
    assert idt.exe('wasm-pack') == 'wasm-pack'
    r = Runner(None)
    assert idt.main([], run=r) == 0
    assert [found['npm'], 'install', '-g', 'pnpm@%s' % idt.tools()['pnpm']['version']] in r.calls
    assert [found['pnpm'], '--version'] in r.calls
