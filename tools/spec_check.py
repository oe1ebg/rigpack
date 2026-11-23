#!/usr/bin/env python3
"""Spec check (SPEC R3): the kit schemas, the dictionaries of every pack and the conformance documents.

    spec_check.py           run every check
    spec_check.py -q        print problems only (the pre-commit hook)
    spec_check.py --kaitai  also compile the .ksy files of the packs with kaitai-struct-compiler (skipped with a note
                            when there are none or the compiler is not installed)

What it checks:

1. The kit schemas in spec/schema/. Every schema has an `x-schema-version`, and spec/schema/versions.json lists the
   version and the sha256 of every schema. A schema whose text changed while its recorded version stayed is an error
   ("changed without a version bump"); so is a version in the schema that versions.json does not record.
2. Every dictionary under packs/*/spec/ validates against its kit schema (Python `jsonschema`, draft 2020-12), and its
   `schema_version` follows the schema's version by the rule of rigpack-spec: before 1.0 the same minor, after 1.0 the
   same major and a minor not above the kit's.
3. Unique keys, and cross-references that resolve: regions to formats, layouts, records and copies; fields to records,
   elements, enums and union tags; undecoded ranges to formats, layouts, regions and fields; check rules to formats and
   codes. Fields lie inside their record, regions tile every fixed layout without a gap, every field type is built in or
   registered by the pack's Rust code (`fn name(&self) -> &'static str` of a `FieldType`). The gate rules and the
   image policy of protocol.json (schema 0.2.0) pass the loader of tools/protocol_gate.py: known match kinds and
   predicates, declared opt-ins, layouts and fields, no refinement in a deny entry, except ids that are allow entries,
   unique ids across the gate lists, the portable regex subset, and policy ranges inside the image without a
   writable range overlapping another or a static preserved part. Each problem names the entry id.
4. The documents under conformance/ follow their schemas: `*.findings.json` (findings.schema.json),
   `normalisation/*.json` (normalisation_case.schema.json), `*.plain.json` and `*.lossless.json` (document.schema.json).

Exit code 0 when everything holds, 1 otherwise. The Rust crate rigpack-spec checks the same things when a pack builds
its Spec; this tool runs them without compiling.
"""
import argparse
import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import protocol_gate  # noqa: E402  (the gate-rule loader shared with the reference twin)

ROOT = pathlib.Path(__file__).resolve().parents[1]

DICTIONARY_SCHEMAS = {
    'fields.json': 'fields.schema.json',
    'enums.json': 'enums.schema.json',
    'protocol.json': 'protocol.schema.json',
    'undecoded.json': 'undecoded.schema.json',
    'check.json': 'check.schema.json',
    'normalisation.json': 'normalisation.schema.json',
    'version.json': 'version.schema.json',
}
REQUIRED_DICTIONARIES = ('fields.json', 'version.json')
GENERIC_CODES = frozenset((
    'structure', 'unknown-bytes', 'known-undecoded', 'value', 'unknown-version', 'round-trip',
    'unverified-model', 'unknown-model',
))
BUILTIN_TYPE = re.compile(
    r'^(u8|s8|[us](16|24|32|40|48|56|64)(le|be)|bits|flag|bytes|bitmap|bcd_le|bcd_be|ascii|utf8|utf16le|utf16be|record|union)$')
REGISTERED_TYPE = re.compile(r'fn\s+name\(&self\)\s*->\s*&\'static\s+str\s*\{\s*"([a-z][a-z0-9_]*)"\s*\}')
SEMVER = re.compile(r'^(\d+)\.(\d+)\.(\d+)$')


def sha256_text(text):
    return hashlib.sha256(text.encode('utf-8')).hexdigest()


def read_json(path):
    return json.loads(pathlib.Path(path).read_text(encoding='utf-8'))


def semver(text):
    m = SEMVER.match(text) if isinstance(text, str) else None
    return tuple(int(x) for x in m.groups()) if m else None


def compatible(declared, kit):
    """The version rule of rigpack-spec (crates/rigpack-spec/src/schema.rs)."""
    if kit[0] == 0:
        return declared[0] == 0 and declared[1] == kit[1]
    return declared[0] == kit[0] and declared[1] <= kit[1]


# ---------------------------------------------------------------------------------------------- the kit schemas

def load_schemas(schema_dir):
    schemas = {}
    for p in sorted(pathlib.Path(schema_dir).glob('*.schema.json')):
        schemas[p.name] = read_json(p)
    return schemas


def check_schema_versions(schema_dir, problems):
    """Every schema has a version, versions.json lists it with the sha256 of the text, and a changed text has a new version."""
    schema_dir = pathlib.Path(schema_dir)
    table_path = schema_dir / 'versions.json'
    if not table_path.is_file():
        problems.append('spec/schema/versions.json is missing')
        return {}
    table = read_json(table_path).get('schemas', {})
    on_disk = {p.name for p in schema_dir.glob('*.schema.json')}
    for name in sorted(on_disk - set(table)):
        problems.append('%s: not listed in versions.json' % name)
    for name in sorted(set(table) - on_disk):
        problems.append('versions.json lists %s, which does not exist' % name)
    for name in sorted(on_disk & set(table)):
        text = (schema_dir / name).read_text(encoding='utf-8')
        version = json.loads(text).get('x-schema-version')
        row = table[name]
        if semver(version) is None:
            problems.append('%s: x-schema-version %r is not x.y.z' % (name, version))
        elif version != row.get('version'):
            problems.append('%s: x-schema-version is %s, versions.json says %s' % (name, version, row.get('version')))
        digest = hashlib.sha256((schema_dir / name).read_bytes()).hexdigest()
        if version == row.get('version') and digest != row.get('sha256'):
            problems.append('%s: the schema changed without a version bump (bump x-schema-version, then update '
                            'versions.json with the new version and sha256)' % name)
    return {n: r.get('version') for n, r in table.items()}


def make_registry(schemas):
    from referencing import Registry, Resource
    return Registry().with_resources([(s['$id'], Resource.from_contents(s)) for s in schemas.values() if '$id' in s])


def validation_errors(schemas, registry, schema_name, document, limit=8):
    from jsonschema import Draft202012Validator
    validator = Draft202012Validator(schemas[schema_name], registry=registry)
    errors = sorted(validator.iter_errors(document), key=lambda e: [str(p) for p in e.absolute_path])
    return ['at /%s: %s' % ('/'.join(str(p) for p in e.absolute_path), e.message[:200]) for e in errors[:limit]]


# ---------------------------------------------------------------------------------------------- a pack's dictionaries

def duplicates(items, what, where, problems):
    seen = set()
    for key in items:
        if key in seen:
            problems.append('%s: %s %r is defined twice' % (where, what, key))
        seen.add(key)


def registered_types(pack_dir):
    names = set()
    for p in sorted(pathlib.Path(pack_dir).glob('src/**/*.rs')):
        names.update(REGISTERED_TYPE.findall(p.read_text(encoding='utf-8')))
    return names


def check_semantics(d, where, types, problems):
    """Unique keys, resolving references and tiling of one pack's dictionaries (d: file name -> JSON)."""
    fields = d.get('fields.json', {})
    formats = {f['key']: f for f in fields.get('formats', [])}
    regions = fields.get('regions', [])
    records = {r['key']: r for r in fields.get('records', [])}
    flist = fields.get('fields', [])
    fkeys = {f['key']: f for f in flist}
    enums = {e['key'] for e in d.get('enums.json', {}).get('enums', [])}
    ranges = d.get('undecoded.json', {}).get('ranges', [])
    check = d.get('check.json', {})
    for what, items in (('format', fields.get('formats', [])), ('region', regions), ('record', fields.get('records', [])),
                        ('field', flist)):
        duplicates([i['key'] for i in items], what, where + '/fields.json', problems)
    duplicates([e['key'] for e in d.get('enums.json', {}).get('enums', [])], 'enum', where + '/enums.json', problems)
    duplicates([r['key'] for r in ranges], 'undecoded range', where + '/undecoded.json', problems)
    duplicates([c['key'] for c in check.get('codes', [])], 'check code', where + '/check.json', problems)
    duplicates([r['key'] for r in check.get('rules', [])], 'check rule', where + '/check.json', problems)
    rkeys = {r['key']: r for r in regions}
    for r in regions:
        at = '%s/fields.json: region %s' % (where, r['key'])
        fmt = formats.get(r['format'])
        if fmt is None:
            problems.append('%s: unknown format %s' % (at, r['format']))
            continue
        layouts = {l['name'] for l in fmt['layouts']}
        for l in r['layouts']:
            if l not in layouts:
                problems.append('%s: format %s has no layout %s' % (at, r['format'], l))
        if r.get('record') and r['record'] not in records:
            problems.append('%s: unknown record %s' % (at, r['record']))
        if r.get('parent') and r['parent'] not in rkeys:
            problems.append('%s: unknown parent %s' % (at, r['parent']))
        c = r.get('copy_of')
        if c and not (c in rkeys and rkeys[c]['format'] == r['format'] and rkeys[c]['size'] == r['size']):
            problems.append('%s: copy_of %s must be a region of the same format and size' % (at, c))
    for f in formats.values():
        if f.get('embeds') and f['embeds'] not in formats:
            problems.append('%s/fields.json: format %s embeds unknown %s' % (where, f['key'], f['embeds']))
        for lay in f['layouts']:
            top = sorted((r for r in regions if r['format'] == f['key'] and lay['name'] in r['layouts'] and not r.get('parent')),
                         key=lambda r: r['offset'])
            at, end = 0, 0
            for r in top:
                if r['offset'] != at:
                    problems.append('%s/fields.json: format %s layout %s: gap or overlap before region %s (offset %d, expected %d)'
                                    % (where, f['key'], lay['name'], r['key'], r['offset'], at))
                at = r['offset'] + r['size']
                end = at
            if not top and not lay.get('variable'):
                problems.append('%s/fields.json: format %s layout %s has no regions' % (where, f['key'], lay['name']))
            elif top and not lay.get('variable') and end != lay['size']:
                problems.append('%s/fields.json: format %s layout %s: the regions end at %d, the layout has %d bytes'
                                % (where, f['key'], lay['name'], end, lay['size']))
    for f in flist:
        at = '%s/fields.json: field %s' % (where, f['key'])
        rec = records.get(f['record'])
        if rec is None:
            problems.append('%s: unknown record %s' % (at, f['record']))
            continue
        if not rec.get('variable') and not f.get('derived') and f['offset'] + f['size'] > rec['size']:
            problems.append('%s: ends at byte %d, the record has %d' % (at, f['offset'] + f['size'], rec['size']))
        if f.get('element') and f['element'] not in records:
            problems.append('%s: unknown element record %s' % (at, f['element']))
        if f['type'] == 'record' and not f.get('element'):
            problems.append('%s: type record without element' % at)
        if f.get('enum') and f['enum'] not in enums:
            problems.append('%s: unknown enum %s' % (at, f['enum']))
        u = f.get('union')
        if u and not (u['tag'] in fkeys and fkeys[u['tag']]['record'] == f['record']):
            problems.append('%s: union tag %s is not a field of the same record' % (at, u['tag']))
        for c in (u or {}).get('cases', []):
            if c['record'] not in records:
                problems.append('%s: unknown union record %s' % (at, c['record']))
        cf = f.get('count_from')
        if cf and not (f.get('count') and cf in fkeys and fkeys[cf]['record'] == f['record'] and not fkeys[cf].get('doc_key')):
            problems.append('%s: count_from %s needs a counted field and an integer field of the same record without doc_key'
                            % (at, cf))
        if f.get('empty_text') is not None and f['type'] not in ('ascii', 'utf8', 'utf16le', 'utf16be'):
            problems.append('%s: empty_text on a field that is not text' % at)
        if not BUILTIN_TYPE.match(f['type']) and f['type'] not in types:
            problems.append('%s: type %s is neither built in nor registered by the pack' % (at, f['type']))
        if f.get('mask') is not None and not re.match(r'^0x[0-9A-Fa-f]+$', f['mask']):
            problems.append('%s: bad mask %s' % (at, f['mask']))
    for u in ranges:
        at = '%s/undecoded.json: range %s' % (where, u['key'])
        fmt = formats.get(u['format'])
        if fmt is None:
            problems.append('%s: unknown format %s' % (at, u['format']))
            continue
        names = {l['name'] for l in fmt['layouts']}
        for l in u['layouts']:
            if l not in names:
                problems.append('%s: format %s has no layout %s' % (at, u['format'], l))
        for k in u.get('regions', []):
            if k not in rkeys:
                problems.append('%s: unknown region %s' % (at, k))
        if u.get('field') and u['field'] not in fkeys:
            problems.append('%s: unknown field %s' % (at, u['field']))
        for v in u.get('values_seen', []):
            if u.get('size') and len(v) != 2 * u['size']:
                problems.append('%s: a value of values_seen is not %d bytes' % (at, u['size']))
    codes = {c['key'] for c in check.get('codes', [])} | GENERIC_CODES
    for r in check.get('rules', []):
        at = '%s/check.json: rule %s' % (where, r['key'])
        if r['code'] not in codes:
            problems.append('%s: code %s is not defined' % (at, r['code']))
        for k in r['formats']:
            if k not in formats:
                problems.append('%s: unknown format %s' % (at, k))
    check_protocol(d.get('protocol.json'), where, problems)
    fv = fields.get('spec_version')
    for name, doc in d.items():
        if name != 'version.json' and doc.get('spec_version') not in (None, fv):
            problems.append('%s/%s: spec_version %s differs from fields.json (%s)' % (where, name, doc.get('spec_version'), fv))
    ver = d.get('version.json', {})
    if ver.get('spec_version') != fv:
        problems.append('%s/version.json: spec_version %s differs from fields.json (%s)' % (where, ver.get('spec_version'), fv))
    codes_models = [m['code'] for m in ver.get('models', [])]
    duplicates(codes_models, 'model', where + '/version.json', problems)
    for f in formats.values():
        for lay in f['layouts']:
            for m in lay.get('models', []):
                if codes_models and m not in codes_models:
                    problems.append('%s/fields.json: layout %s of %s names model %s, which version.json does not list'
                                    % (where, lay['name'], f['key'], m))


def check_protocol(proto, where, problems):
    """References inside protocol.json: steps to framings, sequences to steps, block ranges inside the image and
    without overlap (the same rules rigpack-proto applies when it builds the plan), and the gate rules and the image
    policy (tools/protocol_gate.py, the same refusals as the Rust loader)."""
    if not proto:
        return
    at = where + '/protocol.json'
    framings = [f['key'] for f in proto.get('framings', [])]
    steps = [s['key'] for s in proto.get('steps', [])]
    duplicates(framings, 'framing', at, problems)
    duplicates(steps, 'step', at, problems)
    for s in proto.get('steps', []):
        if s['framing'] not in framings:
            problems.append('%s: step %s names the unknown framing %s' % (at, s['key'], s['framing']))
    for q in proto.get('sequences', []):
        for s in q['steps']:
            if s not in steps:
                problems.append('%s: sequence %s names the unknown step %s' % (at, q['key'], s))
    plan = proto.get('block_plan')
    for direction in ('read', 'write'):
        spans = sorted((r['start'], r['start'] + r['length']) for r in (plan or {}).get(direction, []))
        for start, end in spans:
            if end > plan['image_size']:
                problems.append('%s: block_plan.%s: range at %d leaves the image' % (at, direction, start))
        for (_, e1), (s2, _) in zip(spans, spans[1:]):
            if s2 < e1:
                problems.append('%s: block_plan.%s: range at %d overlaps another range' % (at, direction, s2))
    for problem in protocol_gate.problems(proto):
        problems.append('%s: %s' % (at, problem))
    check_usb(proto.get('usb'), at, problems)
    check_rates(proto, at, problems)


RATE_CHANGE_STEP = 'rate_change'
MAX_RATES = 16


def check_rates(proto, at, problems):
    """rate_search and rate_change of protocol.json (schema 0.3.2), the refusals of rigpack-proto: the probe names a
    sequence whose first step is ident, a rate search needs a serial transport, the rate-change step exists, and a
    sequence uses the step rate_change only when the file has a rate_change object."""
    sequences = {q['key']: q for q in proto.get('sequences', []) if isinstance(q, dict) and 'key' in q}
    search = proto.get('rate_search')
    if isinstance(search, dict):
        if len(search.get('rates', [])) > MAX_RATES:
            problems.append('%s: rate_search: rates has %d candidates, at most %d are allowed'
                            % (at, len(search['rates']), MAX_RATES))
        probe = sequences.get(search.get('probe'))
        if probe is None:
            problems.append('%s: rate_search: probe %s names no sequence' % (at, search.get('probe')))
        elif probe.get('steps', [None])[:1] != ['ident']:
            problems.append('%s: rate_search: the probe sequence %s does not start with the step ident'
                            % (at, search.get('probe')))
        if 'transport' not in proto:
            problems.append('%s: rate_search: a rate search needs a serial transport' % at)
    change = proto.get('rate_change')
    if isinstance(change, dict):
        if change.get('step') not in {s.get('key') for s in proto.get('steps', [])}:
            problems.append('%s: rate_change: step %s names no step' % (at, change.get('step')))
    else:
        for key, q in sequences.items():
            if RATE_CHANGE_STEP in q.get('steps', []):
                problems.append('%s: sequence %s uses the step %s, but the file has no rate_change object'
                                % (at, key, RATE_CHANGE_STEP))


def check_usb(usb, at, problems):
    """The usb object of protocol.json (schema 0.3.0): the OUT endpoint has the direction bit clear, the IN endpoint
    has it set, both have an endpoint number of 1..15, and the IN buffer holds at least one byte. The schema checks the
    same ranges; the explicit check names usb and the member in plain words (rigpack-proto refuses the same cases)."""
    if not isinstance(usb, dict):
        return
    for member, bit in (('endpoint_out', 0), ('endpoint_in', 0x80)):
        value = usb.get(member)
        if not isinstance(value, int) or isinstance(value, bool):
            continue
        if value & 0x80 != bit:
            problems.append('%s: usb.%s 0x%02x must have the direction bit %s'
                            % (at, member, value, 'set' if bit else 'clear'))
        if not 1 <= value & 0x0F <= 15:
            problems.append('%s: usb.%s 0x%02x has an endpoint number outside 1..15' % (at, member, value))
    size = usb.get('in_buffer_size')
    if isinstance(size, int) and size < 1:
        problems.append('%s: usb.in_buffer_size must be at least 1' % at)


def check_pack(pack_dir, schemas, registry, versions, problems):
    pack_dir = pathlib.Path(pack_dir)
    spec_dir = pack_dir / 'spec'
    where = pack_dir.name
    docs = {}
    for name in REQUIRED_DICTIONARIES:
        if not (spec_dir / name).is_file():
            problems.append('%s: spec/%s is missing' % (where, name))
    for p in sorted(spec_dir.glob('*.json')):
        try:
            doc = read_json(p)
        except ValueError as e:
            problems.append('%s/%s: not JSON: %s' % (where, p.name, e))
            continue
        docs[p.name] = doc
        schema_name = DICTIONARY_SCHEMAS.get(p.name)
        if schema_name is None:
            continue  # a dictionary of the pack's own
        for e in validation_errors(schemas, registry, schema_name, doc):
            problems.append('%s/%s: does not follow %s: %s' % (where, p.name, schema_name, e))
        declared, kit = semver(doc.get('schema_version')), semver(versions.get(schema_name))
        if declared is None or kit is None or not compatible(declared, kit):
            problems.append('%s/%s: schema_version %s is not supported by %s %s'
                            % (where, p.name, doc.get('schema_version'), schema_name, versions.get(schema_name)))
    if 'fields.json' in docs and 'version.json' in docs:
        check_semantics(docs, where, registered_types(pack_dir), problems)


def check_conformance(root, schemas, registry, versions, problems):
    base = pathlib.Path(root) / 'conformance'
    if not base.is_dir():
        return 0
    n = 0
    for p in sorted(base.rglob('*.json')):
        rel = p.relative_to(base).as_posix()
        if p.name == 'MANIFEST.json':
            continue
        schema_name = None
        if p.name.endswith('.findings.json'):
            schema_name = 'findings.schema.json'
        elif p.parent.name == 'normalisation':
            schema_name = 'normalisation_case.schema.json'
        elif p.name.endswith(('.plain.json', '.lossless.json')):
            schema_name = 'document.schema.json'
        if schema_name is None:
            continue
        n += 1
        try:
            doc = read_json(p)
        except ValueError as e:
            problems.append('conformance/%s: not JSON: %s' % (rel, e))
            continue
        for e in validation_errors(schemas, registry, schema_name, doc):
            problems.append('conformance/%s: does not follow %s: %s' % (rel, schema_name, e))
        if schema_name != 'document.schema.json':
            declared = semver(doc.get('schema_version'))
            kit = semver(versions.get(schema_name))
            if declared is None or kit is None or not compatible(declared, kit):
                problems.append('conformance/%s: schema_version %s is not supported by %s' % (rel, doc.get('schema_version'), schema_name))
    return n


def check_kaitai(root, notes, problems):
    files = sorted(pathlib.Path(root).glob('packs/*/spec/**/*.ksy')) + sorted(pathlib.Path(root).glob('spec/ksy/*.ksy'))
    if not files:
        notes.append('kaitai: no .ksy files')
        return
    compiler = shutil.which('kaitai-struct-compiler')
    if compiler is None:
        notes.append('kaitai: %d .ksy files, kaitai-struct-compiler is not installed (skipped)' % len(files))
        return
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        for f in files:
            for target in ('python', 'javascript'):
                r = subprocess.run([compiler, '-t', target, '-d', tmp, str(f)], capture_output=True, text=True, encoding='utf-8')
                if r.returncode != 0:
                    problems.append('%s: kaitai-struct-compiler -t %s failed: %s' % (f.relative_to(root), target, r.stderr.strip()[:300]))


def check(root=ROOT, kaitai=False):
    """Run every check under `root`; returns (problems, notes)."""
    root = pathlib.Path(root)
    problems, notes = [], []
    schema_dir = root / 'spec' / 'schema'
    versions = check_schema_versions(schema_dir, problems)
    schemas = load_schemas(schema_dir)
    registry = make_registry(schemas)
    packs = sorted(p for p in root.glob('packs/*') if (p / 'spec').is_dir())
    for pack in packs:
        check_pack(pack, schemas, registry, versions, problems)
    n = check_conformance(root, schemas, registry, versions, problems)
    notes.append('%d schemas, %d packs, %d conformance documents' % (len(schemas), len(packs), n))
    if kaitai:
        check_kaitai(root, notes, problems)
    return problems, notes


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--kaitai', action='store_true', help='also compile the .ksy files')
    ap.add_argument('-q', '--quiet', action='store_true', help='print problems only')
    ap.add_argument('--root', default=str(ROOT), help='repository root (default: this repository)')
    args = ap.parse_args(argv)
    problems, notes = check(args.root, args.kaitai)
    for n in notes:
        if not args.quiet:
            print(n)
    for p in problems:
        print('error: ' + p)
    if problems:
        print('%d problem(s)' % len(problems))
        return 1
    if not args.quiet:
        print('spec check: ok')
    return 0


if __name__ == '__main__':
    sys.exit(main())
