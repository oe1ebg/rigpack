"""rigpack-proto stays sans-IO and gate-free (ADR 0007, SPEC R8, G3): its manifest and sources are scanned."""
import pathlib
import re

CRATE = pathlib.Path(__file__).resolve().parents[2] / 'crates' / 'rigpack-proto'
ALLOWED_DEPENDENCIES = {'rigpack-spec', 'serde', 'serde_json', 'thiserror'}
# test-only: the integration tier replays the toyclone sequences through the pack's hooks (never a normal dependency)
ALLOWED_DEV_DEPENDENCIES = {'rigpack-pack-toyclone'}
FORBIDDEN = ('std::net', 'std::fs', 'std::time::Instant', 'SystemTime', 'async ', '.await', 'unsafe', 'std::io::Write')
PUBLIC_TYPE = re.compile(r'pub\s+(?:struct|enum|trait|type)\s+(\w+)')


def sources():
    return sorted((CRATE / 'src').rglob('*.rs'))


def dependencies(manifest, tables=('dependencies', 'dev-dependencies', 'build-dependencies')):
    """Names in the given dependency tables."""
    names, table = set(), None
    for line in manifest.splitlines():
        s = line.strip()
        if s.startswith('['):
            table = s.strip('[]')
            continue
        if table in tables and '=' in s and not s.startswith('#'):
            names.add(s.split('=', 1)[0].strip().split('.')[0])
    return names


def test_the_crate_exists_and_is_a_workspace_member():
    root = CRATE.parents[1] / 'Cargo.toml'
    assert 'crates/rigpack-proto' in root.read_text(encoding='utf-8')
    manifest = (CRATE / 'Cargo.toml').read_text(encoding='utf-8')
    assert 'name = "rigpack-proto"' in manifest
    assert re.search(r'\[lints\]\s*workspace = true', manifest)


def test_only_the_allowed_dependencies():
    manifest = (CRATE / 'Cargo.toml').read_text(encoding='utf-8')
    assert dependencies(manifest, ('dependencies', 'build-dependencies')) == ALLOWED_DEPENDENCIES
    assert dependencies(manifest, ('dev-dependencies',)) == ALLOWED_DEV_DEPENDENCIES


def test_no_io_clock_async_or_unsafe_in_the_sources():
    assert sources()
    for path in sources():
        text = path.read_text(encoding='utf-8')
        for word in FORBIDDEN:
            assert word not in text, '%s uses %r' % (path.relative_to(CRATE), word)


def test_no_gate_and_no_write_policy_module():
    src = CRATE / 'src'
    assert not list(src.glob('gate*')) and not list(src.glob('write_policy*'))


def test_no_public_transport_type_apart_from_the_settings():
    for path in sources():
        for name in PUBLIC_TYPE.findall(path.read_text(encoding='utf-8')):
            assert 'Transport' not in name or name == 'TransportSettings', '%s: %s' % (path.name, name)


def test_the_send_docs_say_that_only_the_gate_makes_transport_values():
    sentence = 'Only the gate may turn frame bytes into transport values'
    assert sentence in (CRATE / 'src' / 'action.rs').read_text(encoding='utf-8')
    lib = (CRATE / 'src' / 'lib.rs').read_text(encoding='utf-8').replace('\n//! ', ' ')
    assert sentence.lower() in lib.lower()


def test_the_scanner_catches_what_it_should():
    text = '[dependencies]\nserde.workspace = true\ntokio = "1"\n[lints]\nworkspace = true\n'
    assert dependencies(text) == {'serde', 'tokio'}
    assert dependencies(text) != ALLOWED_DEPENDENCIES
