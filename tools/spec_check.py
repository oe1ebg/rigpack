#!/usr/bin/env python3
"""Spec check (SPEC R3): schema versions, schema validity and schema_version compatibility.

    spec_check.py           run every check
    spec_check.py -q        print problems only (the pre-commit hook)

What it checks:

1. The kit schemas in spec/schema/. Every schema has an `x-schema-version` (x.y.z), and spec/schema/versions.json lists
   the version and the sha256 of every schema. A schema whose text changed while its recorded version stayed is an
   error ("changed without a version bump"); so is a version in the schema that versions.json does not record.
2. Every dictionary under packs/*/spec/ validates against its kit schema (Python `jsonschema`, draft 2020-12), and its
   `schema_version` follows the schema's version by the rule of rigpack-spec: before 1.0 the same minor (or a minor the schema lists in `x-compatible-minors`), after 1.0 the
   same major and a minor not above the kit's.
3. The binding API dictionary spec/dictionary/binding_api.json validates against binding_api.schema.json, and its
   `schema_version` follows that schema's version by the same rule. A missing or invalid dictionary is a problem.
4. The documents under conformance/ follow their schemas: `*.findings.json` (findings.schema.json),
   `normalisation/*.json` (normalisation_case.schema.json), `api_edits/*.json` (api_edit_case.schema.json), `lookup/*.json` (lookup_case.schema.json), `ports/*.json` (port_case.schema.json), `schema/*.json` (schema_case.schema.json),
   `ui_e2e/*.json` (ui_e2e_case.schema.json; its `.lossless.json` is a document), `capture_import/*.usb.json` (capture_import.schema.json) and `capture_import/*.expected.json` (cli_results.schema.json), `*.plain.json` and `*.lossless.json`
   (document.schema.json).

The semantic checks (unique keys, references, tiling, field types, check rules, protocol and gate rules) live once, in
the Rust loaders: rigpack-spec `Spec::new`, rigpack-codec `Kit::validate` and rigpack-proto. They run at `cargo test`.
The pre-commit hook runs only this tool.

Exit code 0 when everything holds, 1 otherwise.
"""
import argparse
import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]

DICTIONARY_SCHEMAS = {
    'fields.json': 'fields.schema.json',
    'enums.json': 'enums.schema.json',
    'protocol.json': 'protocol.schema.json',
    'undecoded.json': 'undecoded.schema.json',
    'check.json': 'check.schema.json',
    'conversion.json': 'conversion.schema.json',
    'normalisation.json': 'normalisation.schema.json',
    'version.json': 'version.schema.json',
}
REQUIRED_DICTIONARIES = ('fields.json', 'version.json')
SEMVER = re.compile(r'^(\d+)\.(\d+)\.(\d+)$')


def sha256_text(text):
    return hashlib.sha256(text.encode('utf-8')).hexdigest()


def read_json(path):
    return json.loads(pathlib.Path(path).read_text(encoding='utf-8'))


def semver(text):
    m = SEMVER.match(text) if isinstance(text, str) else None
    return tuple(int(x) for x in m.groups()) if m else None


def compatible(declared, kit, also=()):
    """The version rule of rigpack-spec (crates/rigpack-spec/src/schema.rs).

    `also` lists the earlier (major, minor) lines a schema declares in `x-compatible-minors`."""
    if kit[0] == 0:
        return declared[0] == 0 and (declared[1] == kit[1] or (0, declared[1]) in also)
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


def compatible_minors(schema):
    """The (major, minor) lines of the schema's `x-compatible-minors`, e.g. ["0.3"]."""
    out = []
    for text in schema.get('x-compatible-minors', []):
        major, minor = text.split('.')
        out.append((int(major), int(minor)))
    return tuple(out)


def make_registry(schemas):
    from referencing import Registry, Resource
    return Registry().with_resources([(s['$id'], Resource.from_contents(s)) for s in schemas.values() if '$id' in s])


def validation_errors(schemas, registry, schema_name, document, limit=8):
    from jsonschema import Draft202012Validator
    validator = Draft202012Validator(schemas[schema_name], registry=registry)
    errors = sorted(validator.iter_errors(document), key=lambda e: [str(p) for p in e.absolute_path])
    return ['at /%s: %s' % ('/'.join(str(p) for p in e.absolute_path), e.message[:200]) for e in errors[:limit]]


def check_pack(pack_dir, schemas, registry, versions, problems):
    pack_dir = pathlib.Path(pack_dir)
    spec_dir = pack_dir / 'spec'
    where = pack_dir.name
    for name in REQUIRED_DICTIONARIES:
        if not (spec_dir / name).is_file():
            problems.append('%s: spec/%s is missing' % (where, name))
    for p in sorted(spec_dir.glob('*.json')):
        try:
            doc = read_json(p)
        except ValueError as e:
            problems.append('%s/%s: not JSON: %s' % (where, p.name, e))
            continue
        schema_name = DICTIONARY_SCHEMAS.get(p.name)
        if schema_name is None:
            continue  # a dictionary of the pack's own
        for e in validation_errors(schemas, registry, schema_name, doc):
            problems.append('%s/%s: does not follow %s: %s' % (where, p.name, schema_name, e))
        declared, kit = semver(doc.get('schema_version')), semver(versions.get(schema_name))
        if declared is None or kit is None or not compatible(declared, kit, compatible_minors(schemas[schema_name])):
            problems.append('%s/%s: schema_version %s is not supported by %s %s'
                            % (where, p.name, doc.get('schema_version'), schema_name, versions.get(schema_name)))


def check_binding_api(root, schemas, registry, versions, problems):
    """spec/dictionary/binding_api.json follows binding_api.schema.json and its version."""
    name, schema_name = 'binding_api.json', 'binding_api.schema.json'
    path = pathlib.Path(root) / 'spec' / 'dictionary' / name
    if not path.is_file():
        problems.append('spec/dictionary/%s is missing' % name)
        return
    try:
        doc = read_json(path)
    except ValueError as e:
        problems.append('spec/dictionary/%s: not JSON: %s' % (name, e))
        return
    if schema_name not in schemas:
        problems.append('spec/schema/%s is missing' % schema_name)
        return
    for e in validation_errors(schemas, registry, schema_name, doc):
        problems.append('spec/dictionary/%s: does not follow %s: %s' % (name, schema_name, e))
    declared, kit = semver(doc.get('schema_version')), semver(versions.get(schema_name))
    if declared is None or kit is None or not compatible(declared, kit, compatible_minors(schemas[schema_name])):
        problems.append('spec/dictionary/%s: schema_version %s is not supported by %s %s'
                        % (name, doc.get('schema_version'), schema_name, versions.get(schema_name)))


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
        elif p.parent.name == 'api_edits':
            schema_name = 'api_edit_case.schema.json'
        elif p.name.endswith(('.plain.json', '.lossless.json')):
            schema_name = 'document.schema.json'
        elif p.parent.name == 'lookup':
            schema_name = 'lookup_case.schema.json'
        elif p.parent.name == 'ports':
            schema_name = 'port_case.schema.json'
        elif p.parent.name == 'schema':
            schema_name = 'schema_case.schema.json'
        elif p.parent.name == 'ui_e2e':
            schema_name = 'ui_e2e_case.schema.json'
        elif p.parent.name == 'capture_import' and p.name.endswith('.usb.json'):
            schema_name = 'capture_import.schema.json'
        elif p.parent.name == 'capture_import' and p.name.endswith('.expected.json'):
            schema_name = 'cli_results.schema.json'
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
        if schema_name != 'document.schema.json' and not p.name.endswith('.expected.json'):
            declared = semver(doc.get('schema_version'))
            kit = semver(versions.get(schema_name))
            if declared is None or kit is None or not compatible(declared, kit, compatible_minors(schemas[schema_name])):
                problems.append('conformance/%s: schema_version %s is not supported by %s' % (rel, doc.get('schema_version'), schema_name))
    return n


def check(root=ROOT):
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
    check_binding_api(root, schemas, registry, versions, problems)
    n = check_conformance(root, schemas, registry, versions, problems)
    notes.append('%d schemas, %d packs, %d conformance documents' % (len(schemas), len(packs), n))
    return problems, notes


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('-q', '--quiet', action='store_true', help='print problems only')
    ap.add_argument('--root', default=str(ROOT), help='repository root (default: this repository)')
    args = ap.parse_args(argv)
    problems, notes = check(args.root)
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
