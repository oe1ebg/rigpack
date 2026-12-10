#!/usr/bin/env python3
"""Schema freeze check (SPEC R3, ADR 0041): every kit schema against the frozen record.

    check_schema_freeze.py                 run every check against the merge base of HEAD and origin/main
    check_schema_freeze.py --base REF      compare the record with the record at git revision REF
    check_schema_freeze.py -q              print problems only

What it checks:

1. Every kit schema in spec/schema/ (`*.schema.json`) has an entry in spec/schema/frozen.json, every entry has a schema,
   the sha256 of the file bytes equals the entry's sha256 and `x-schema-version` equals the entry's version. A version
   bump never makes a changed schema pass: the record entry must be updated as well, and that is an owner decision.
2. Every approval line of the record has exactly the fields owner, date (YYYY-MM-DD), schema (a kit schema file name)
   and change, and none is malformed.
3. The record in the working tree is compared with the record at the base revision. An entry that changed (version or
   sha256), was added or was removed needs a new approval line (one that the base record does not have) whose schema is
   that entry's schema.

The base is `--base REF`, or else the merge base of HEAD and origin/main (origin/main must be fetched, with full
history). When the base cannot be resolved, or has no record file, the check fails: there is no skip, and the result does
not depend on the environment. The checks of 1 and 2 still run and report their problems.

Exit code 0 when everything holds, 1 otherwise.
"""
import argparse
import datetime
import hashlib
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]

SCHEMA_DIR = 'spec/schema'
RECORD = 'spec/schema/frozen.json'
APPROVAL_FIELDS = {'owner', 'date', 'schema', 'change'}
SCHEMA_NAME = re.compile(r'^[A-Za-z0-9_.-]+\.schema\.json$')
DATE = re.compile(r'^\d{4}-\d{2}-\d{2}$')


def git(root, *args):
    """Run git in `root`; returns (ok, stdout, stderr text). A missing git program is a failure, not an exception."""
    try:
        done = subprocess.run(['git', '-C', str(root), *args], capture_output=True, text=True, encoding='utf-8')
    except OSError as e:
        return False, '', str(e)
    return done.returncode == 0, done.stdout, done.stderr


def schema_files(root):
    return sorted(p.name for p in (pathlib.Path(root) / SCHEMA_DIR).glob('*.schema.json'))


def parse_record(text, where, problems):
    """The record as a dict with a `schemas` object, or None after a problem."""
    try:
        record = json.loads(text)
    except ValueError as e:
        problems.append('%s: not valid JSON: %s' % (where, e))
        return None
    if not isinstance(record, dict) or not isinstance(record.get('schemas'), dict):
        problems.append('%s: has no schemas object' % where)
        return None
    return record


def check_entries(root, record, problems):
    """Digest, version and presence of every schema against the entries of the record."""
    entries = record['schemas']
    on_disk = schema_files(root)
    for name in on_disk:
        if name not in entries:
            problems.append('%s: has no entry in the frozen record %s' % (name, RECORD))
    for name in sorted(set(entries) - set(on_disk)):
        problems.append('the frozen record %s has an entry for %s, which does not exist' % (RECORD, name))
    for name in on_disk:
        entry = entries.get(name)
        if entry is None:
            continue
        if not (isinstance(entry, dict) and isinstance(entry.get('version'), str) and isinstance(entry.get('sha256'), str)):
            problems.append('the frozen record entry for %s needs a version and a sha256 text' % name)
            continue
        data = (pathlib.Path(root) / SCHEMA_DIR / name).read_bytes()
        try:
            version = json.loads(data.decode('utf-8')).get('x-schema-version')
        except (ValueError, AttributeError):
            problems.append('%s: not a JSON object' % name)
            continue
        if version != entry['version']:
            problems.append('%s: x-schema-version is %s, the frozen record says %s' % (name, version, entry['version']))
        if hashlib.sha256(data).hexdigest() != entry['sha256']:
            problems.append('%s: the schema differs from its frozen record entry (sha256); the frozen record entry is not '
                            'updated, and a change after 1.0 needs the owner\'s approval line' % name)


def approval_problem(line):
    """Why an approval line is malformed, or None."""
    if not isinstance(line, dict):
        return 'is not an object'
    if set(line) != APPROVAL_FIELDS:
        return 'must have exactly the fields owner, date, schema and change'
    for field in ('owner', 'change'):
        if not isinstance(line[field], str) or not line[field].strip():
            return '%s must be a non-empty text' % field
    date = line['date']
    if not isinstance(date, str) or not DATE.match(date):
        return 'date must be YYYY-MM-DD'
    try:
        datetime.date.fromisoformat(date)
    except ValueError:
        return 'date is not a calendar date'
    if not isinstance(line['schema'], str) or not SCHEMA_NAME.match(line['schema']):
        return 'schema must be a kit schema file name'
    return None


def check_approvals(record, problems):
    """Every approval line is well formed; returns the well-formed ones."""
    approvals = record.get('approvals')
    if not isinstance(approvals, list):
        problems.append('%s: approvals must be a list' % RECORD)
        return []
    good = []
    for i, line in enumerate(approvals):
        why = approval_problem(line)
        if why:
            problems.append('%s: approval line %d %s' % (RECORD, i + 1, why))
        else:
            good.append(line)
    return good


def resolve_base(root, base, problems):
    """The revision to compare with, or None after a problem."""
    if base:
        ok, out, _ = git(root, 'rev-parse', '--verify', '--quiet', base + '^{commit}')
        if not ok:
            problems.append('the base could not be resolved: %s is not a revision of this repository' % base)
            return None
        return out.strip()
    ok, out, _ = git(root, 'rev-parse', '--is-shallow-repository')
    if not ok:
        problems.append('the base could not be resolved: no git repository here (give --base REF in one)')
        return None
    if out.strip() == 'true':
        problems.append('the base could not be resolved: the history is shallow (fetch the full history and origin/main)')
        return None
    ok, out, _ = git(root, 'merge-base', 'HEAD', 'origin/main')
    if not ok or not out.strip():
        problems.append('the base could not be resolved: no merge base of HEAD and origin/main '
                        '(fetch origin/main, or give --base REF)')
        return None
    return out.strip()


def canonical(line):
    return json.dumps(line, sort_keys=True)


def check_against_base(root, record, good, base, problems):
    rev = resolve_base(root, base, problems)
    if rev is None:
        return
    ok, text, _ = git(root, 'show', '%s:./%s' % (rev, RECORD))
    if not ok:
        problems.append('the base %s has no frozen record %s' % (base or rev[:12], RECORD))
        return
    old = parse_record(text, 'the frozen record %s at the base' % RECORD, problems)
    if old is None:
        return
    old_entries, entries = old['schemas'], record['schemas']
    changed = sorted(n for n in set(old_entries) | set(entries) if old_entries.get(n) != entries.get(n))
    old_lines = old.get('approvals')
    seen = {}
    for line in old_lines if isinstance(old_lines, list) else []:
        seen[canonical(line)] = seen.get(canonical(line), 0) + 1
    new_schemas = set()
    for line in good:  # the well-formed lines that the base record does not have
        key = canonical(line)
        if seen.get(key, 0) > 0:
            seen[key] -= 1
        else:
            new_schemas.add(line['schema'])
    for name in changed:
        if name in new_schemas:
            continue
        what = 'added' if name not in old_entries else 'removed' if name not in entries else 'changed'
        problems.append('%s: the frozen record entry was %s since the base and has no new approval line naming it'
                        % (name, what))


def check(root=ROOT, base=None):
    """Run every check under `root`; returns (problems, notes)."""
    root = pathlib.Path(root)
    problems, notes = [], []
    path = root / RECORD
    if not path.is_file():
        problems.append('the frozen record %s is missing' % RECORD)
        return problems, notes
    record = parse_record(path.read_text(encoding='utf-8'), 'the frozen record ' + RECORD, problems)
    if record is None:
        return problems, notes
    check_entries(root, record, problems)
    good = check_approvals(record, problems)
    check_against_base(root, record, good, base, problems)
    notes.append('%d schemas, %d approval lines' % (len(schema_files(root)), len(good)))
    return problems, notes


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('-q', '--quiet', action='store_true', help='print problems only')
    ap.add_argument('--root', default=str(ROOT), help='repository root (default: this repository)')
    ap.add_argument('--base', default=None, help='git revision of the base record (default: merge base of HEAD and origin/main)')
    args = ap.parse_args(argv)
    problems, notes = check(args.root, args.base)
    if not args.quiet:
        for n in notes:
            print(n)
    for p in problems:
        print('error: ' + p)
    if problems:
        print('%d problem(s)' % len(problems))
        return 1
    if not args.quiet:
        print('schema freeze check: ok')
    return 0


if __name__ == '__main__':
    sys.exit(main())
