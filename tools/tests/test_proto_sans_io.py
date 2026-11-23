"""rigpack-proto stays sans-IO, and the gate is the only maker of gated frames (ADR 0007, ADR 0012, SPEC R8, R9, G3):
its manifest and sources are scanned."""
import pathlib
import re

CRATE = pathlib.Path(__file__).resolve().parents[2] / 'crates' / 'rigpack-proto'
# regex: the portable regex subset of gate entries (the schema validator of rigpack-spec uses it already)
ALLOWED_DEPENDENCIES = {'rigpack-spec', 'serde', 'serde_json', 'thiserror', 'regex'}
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


def constructors(text_of):
    """Relative paths of the sources that construct a GatedFrame and of those that construct an ApprovedImage."""
    frames, images = set(), set()
    for path in sources():
        rel = path.relative_to(CRATE / 'src').as_posix()
        text = text_of(path)
        if 'GatedFrame::new(' in text or re.search(literal('GatedFrame'), text):
            frames.add(rel)
        if re.search(literal('ApprovedImage'), text):
            images.add(rel)
    return frames, images


def test_only_the_gate_makes_gated_frames_and_only_the_policy_approves_images():
    frames, images = constructors(lambda p: p.read_text(encoding='utf-8'))
    assert frames, 'no source constructs a GatedFrame: the scan finds nothing'
    assert images, 'no source constructs an ApprovedImage: the scan finds nothing'
    assert all(rel.startswith('gate/') for rel in frames), sorted(frames)
    assert all(rel.startswith('write_policy/') for rel in images), sorted(images)


def test_a_literal_outside_the_gate_is_found():
    frames, images = constructors(lambda p: 'let f = GatedFrame { x: 1 }; let i = ApprovedImage { x: 1 };')
    assert any(not rel.startswith('gate/') for rel in frames)
    assert any(not rel.startswith('write_policy/') for rel in images)
    frames, images = constructors(lambda p: 'pub struct GatedFrame { x: u8 } impl GatedFrame { }')
    assert frames == set() and images == set()


def literal(name):
    """A struct literal of `name` (not its definition, an impl block or a return type)."""
    return r'(?<!struct )(?<!impl )(?<!-> )\b%s \{' % name


def test_no_public_transport_type_apart_from_the_settings():
    for path in sources():
        for name in PUBLIC_TYPE.findall(path.read_text(encoding='utf-8')):
            assert 'Transport' not in name or name == 'TransportSettings', '%s: %s' % (path.name, name)


def test_the_scanner_catches_what_it_should():
    text = '[dependencies]\nserde.workspace = true\ntokio = "1"\n[lints]\nworkspace = true\n'
    assert dependencies(text) == {'serde', 'tokio'}
    assert dependencies(text) != ALLOWED_DEPENDENCIES
