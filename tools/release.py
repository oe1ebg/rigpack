#!/usr/bin/env python3
"""Release helper (SPEC R17, ADR 0029, docs/RELEASING.md). Nothing here publishes anything.

  release.py bump X.Y.Z [--dry-run] [--date YYYY-MM-DD]   set the one workspace version everywhere it lives and
                                                          write the CHANGELOG.md section from the Conventional
                                                          Commits since the last tag
  release.py check vX.Y.Z                                 every version agrees with the tag and CHANGELOG.md has its
                                                          section (the release workflow runs this first)
  release.py notes vX.Y.Z                                 print the CHANGELOG.md section of that version
  release.py source-archive vX.Y.Z --out DIR              DIR/rigpack-vX.Y.Z.tar.gz of the tagged tree, the same bytes
                                                          for the same tag
  release.py checksums DIR                                SHA256SUMS for every file of DIR

The tool never commits, tags or pushes: the owner reviews the diff, commits `chore(release): vX.Y.Z`, signs, tags and pushes.
Standard library and git only.
"""
import argparse
import datetime
import gzip
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SEMVER = re.compile(r'^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$')
TAG = re.compile(r'^v((?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))$')
DATE = re.compile(r'^\d{4}-\d{2}-\d{2}$')

# Where the one workspace version lives (relative to the root).
CARGO_TOML = 'Cargo.toml'
CARGO_LOCK = 'Cargo.lock'
PACKAGE_JSONS = ('package.json', 'packages/rigpack-js/package.json')
PYPROJECT = 'products/testkit/py/pyproject.toml'
UV_LOCK = 'products/testkit/py/uv.lock'
UV_LOCK_PACKAGES = {'rigpack-testkit'}

# Conventional Commit type -> changelog heading, in the order printed.
GROUPS = [
    ('feat', 'Features'), ('fix', 'Fixes'), ('spec', 'Spec'), ('perf', 'Performance'), ('refactor', 'Refactoring'),
    ('docs', 'Documentation'), ('test', 'Tests'), ('build', 'Build'), ('ci', 'CI'), ('other', 'Other'),
]
KNOWN = {k for k, _ in GROUPS}
COMMIT = re.compile(r'^(?P<type>[a-z]+)(?:\((?P<scope>[^)]*)\))?(?P<bang>!)?:\s*(?P<subject>.+)$')
ROUND_SUFFIX = re.compile(r' \(round \d+\)$')
INTRO ='# Changelog\n\nGenerated from Conventional Commits by `release.py bump`; edit freely before committing.\n'


class ReleaseError(Exception):
    pass


def parse_version(text):
    m = SEMVER.match(text)
    if not m:
        raise ReleaseError('%r is not a version X.Y.Z' % text)
    return tuple(int(x) for x in m.groups())


def read_text(path):
    """The text of a file with its line endings untouched."""
    with open(path, 'r', encoding='utf-8', newline='') as f:
        return f.read()


def write_text(path, text):
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(text)


# --- where the version lives -------------------------------------------------------------------------------------

def _cargo_workspace_span(text):
    m = re.search(r'^\[workspace\.package\]\r?\n(?:(?!\[).*\n)*?(version\s*=\s*")([^"]+)(")', text, re.M)
    if not m:
        raise ReleaseError('%s: no version in [workspace.package]' % CARGO_TOML)
    return m


def _pyproject_span(text):
    m = re.search(r'^\[project\]\r?\n(?:(?!\[).*\n)*?^(version\s*=\s*")([^"]+)(")', text, re.M)
    if not m:
        raise ReleaseError('%s: no version in [project]' % PYPROJECT)
    return m


def _json_span(text):
    return re.search(r'^(  "version":\s*")([^"]+)(")', text, re.M)


def _lock_blocks(text, names):
    """(name, start, end, version) of the version of the [[package]] blocks with the given names (Cargo.lock, uv.lock)."""
    out = []
    for m in re.finditer(r'^name = "([^"]+)"\r?\nversion = "([^"]+)"', text, re.M):
        if m.group(1) in names:
            out.append((m.group(1), m.start(2), m.end(2), m.group(2)))
    return out


def workspace_crates(root):
    """The package names of the member crates, from `members` in the root Cargo.toml."""
    m = re.search(r'^members\s*=\s*\[([^\]]*)\]', read_text(root / CARGO_TOML), re.M)
    if not m:
        raise ReleaseError('%s: no members in [workspace]' % CARGO_TOML)
    names = set()
    for member in re.findall(r'"([^"]+)"', m.group(1)):
        p = root / member / 'Cargo.toml'
        if not p.exists():
            raise ReleaseError('%s/Cargo.toml: workspace member without a manifest' % member)
        n = re.search(r'^name\s*=\s*"([^"]+)"', read_text(p), re.M)
        if n:
            names.add(n.group(1))
    return names


def read_versions(root):
    """{label: version} for every place the version lives ('(none)' for a package.json without one)."""
    found = {}
    found[CARGO_TOML] = _cargo_workspace_span(read_text(root / CARGO_TOML)).group(2)
    found[PYPROJECT] = _pyproject_span(read_text(root / PYPROJECT)).group(2)
    for rel in PACKAGE_JSONS:
        m = _json_span(read_text(root / rel))
        found[rel] = m.group(2) if m else '(none)'
    lock = root / CARGO_LOCK
    if lock.exists():
        for name, _, _, v in _lock_blocks(read_text(lock), workspace_crates(root)):
            found['%s:%s' % (CARGO_LOCK, name)] = v
    uvlock = root / UV_LOCK
    if uvlock.exists():
        for name, _, _, v in _lock_blocks(read_text(uvlock), UV_LOCK_PACKAGES):
            found['%s:%s' % (UV_LOCK, name)] = v
    return found


def disagreement(versions, expected=None):
    want = expected or next(iter(versions.values()))
    return ['%s: %s (expected %s)' % (k, v, want) for k, v in versions.items() if v != want]


def _replace_span(text, start, end, new):
    return text[:start] + new + text[end:]


def write_versions(root, new):
    """Rewrite every version in place (text edits, formatting untouched). Returns the files changed."""
    changed = []

    def put(rel, text):
        path = root / rel
        if text != read_text(path):
            write_text(path, text)
            changed.append(rel)

    t = read_text(root / CARGO_TOML)
    m = _cargo_workspace_span(t)
    put(CARGO_TOML, _replace_span(t, m.start(2), m.end(2), new))
    t = read_text(root / PYPROJECT)
    m = _pyproject_span(t)
    put(PYPROJECT, _replace_span(t, m.start(2), m.end(2), new))
    for rel in PACKAGE_JSONS:
        t = read_text(root / rel)
        m = _json_span(t)
        if not m:
            raise ReleaseError('%s: no "version"' % rel)
        t = _replace_span(t, m.start(2), m.end(2), new)
        json.loads(t)
        put(rel, t)
    for rel, names in ((CARGO_LOCK, workspace_crates(root)), (UV_LOCK, UV_LOCK_PACKAGES)):
        if (root / rel).exists():
            t = read_text(root / rel)
            for _, s, e, _ in reversed(_lock_blocks(t, names)):
                t = _replace_span(t, s, e, new)
            put(rel, t)
    return changed


# --- changelog ---------------------------------------------------------------------------------------------------

def git(root, *args):
    r = subprocess.run(['git', '-C', str(root)] + list(args), stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if r.returncode != 0:
        raise ReleaseError('git %s: %s' % (' '.join(args), r.stderr.decode('utf-8', 'replace').strip()))
    return r.stdout


def git_text(root, *args):
    return git(root, *args).decode('utf-8', 'replace')


def last_tag(root):
    try:
        return git_text(root, 'describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*').strip() or None
    except ReleaseError:
        return None


def commits_since(root, tag):
    rng = ['%s..HEAD' % tag] if tag else ['HEAD']
    try:
        out = git_text(root, 'log', '--no-merges', '--format=%h%x1f%s%x1f%b%x1e', *rng)
    except ReleaseError:
        if tag:
            raise
        return []  # no commit at all
    result = []
    for rec in out.split('\x1e'):
        if not rec.strip():
            continue
        h, subject, body = (rec.strip('\n').split('\x1f') + ['', ''])[:3]
        result.append((h.strip(), subject.strip(), body))
    return result


def classify(subject, body=''):
    """(group, scope, text, breaking) of a commit; None for a release commit."""
    m = COMMIT.match(subject)
    if not m:
        return ('other', '', subject, 'BREAKING CHANGE' in body)
    typ, scope = m.group('type'), m.group('scope') or ''
    if typ == 'chore' and scope == 'release':
        return None
    group = typ if typ in KNOWN and typ != 'other' else 'other'
    return (group, scope, m.group('subject'), bool(m.group('bang')) or 'BREAKING CHANGE' in body)


def changelog_section(version, commits, date):
    groups = {k: [] for k, _ in GROUPS}
    entries = {}
    for h, subject, body in commits:
        c = classify(subject, body)
        if c is None:
            continue
        group, scope, text, breaking = c
        text = ROUND_SUFFIX.sub('', text)
        key = (group, scope, text)
        if key in entries:  # an older commit of a change already listed: the newest hash and position stay
            entries[key][0] = entries[key][0] or breaking
            continue
        entries[key] = [breaking, None]
        groups[group].append(entries[key])
        entries[key][1] = (scope, text, h)
    for key in groups:
        groups[key] = ['- %s%s%s (%s)' % ('**%s:** ' % e[1][0] if e[1][0] else '', 'BREAKING: ' if e[0] else '', e[1][1], e[1][2])
                       for e in groups[key]]
    lines = ['## v%s - %s' % (version, date), '']
    found = False
    for key, title in GROUPS:
        if groups[key]:
            found = True
            lines += ['### ' + title, ''] + groups[key] + ['']
    if not found:
        lines += ['No changes recorded.', '']
    return '\n'.join(lines)


def section_of(text, version):
    m = re.search(r'^## v%s(?:[ \t].*)?\r?\n' % re.escape(version), text, re.M)
    if not m:
        return None
    nxt = re.search(r'^## ', text[m.end():], re.M)
    end = m.end() + nxt.start() if nxt else len(text)
    return text[m.start():end].rstrip('\r\n') + '\n'


def add_section(text, section):
    if not text.strip():
        text = INTRO
    m = re.search(r'^## ', text, re.M)
    if m:
        return text[:m.start()] + section + '\n' + text[m.start():]
    return text.rstrip('\n') + '\n\n' + section


# --- commands ----------------------------------------------------------------------------------------------------

def cmd_bump(root, new, dry_run=False, date=None, out=print):
    newv = parse_version(new)
    if date is not None and not DATE.match(date):
        raise ReleaseError('--date must be YYYY-MM-DD, got %r' % date)
    versions = read_versions(root)
    bad = disagreement(versions)
    if bad:
        raise ReleaseError('versions disagree before the bump; fix first' + ':' + '\n  ' + '\n  '.join(bad))
    cur = next(iter(versions.values()))
    if parse_version(cur) >= newv:
        raise ReleaseError('new version %s must be higher than the current %s' % (new, cur))
    cl = root / 'CHANGELOG.md'
    old_text = read_text(cl) if cl.exists() else ''
    if section_of(old_text, new):
        raise ReleaseError('CHANGELOG.md already has a section for v%s' % new)
    tag = last_tag(root)
    section = changelog_section(new, commits_since(root, tag), date or datetime.date.today().isoformat())
    if dry_run:
        out('would bump %s -> %s (changes since %s):\n\n%s' % (cur, new, tag or 'the beginning', section))
        return []
    changed = write_versions(root, new)
    write_text(cl, add_section(old_text, section))
    changed.append('CHANGELOG.md')
    out('bumped %s -> %s; changed: %s' % (cur, new, ', '.join(changed)))
    out('review the diff, then commit as "chore(release): v%s" (signed), tag v%s (signed) and push; nothing was committed' % (new, new))
    return changed


def _tag_version(tag):
    m = TAG.match(tag)
    if not m:
        raise ReleaseError('%r is not a release tag vX.Y.Z' % tag)
    return m.group(1)


def cmd_check(root, tag, out=print):
    version = _tag_version(tag)
    problems = disagreement(read_versions(root), version)
    cl = root / 'CHANGELOG.md'
    if not cl.exists() or not section_of(read_text(cl), version):
        problems.append('CHANGELOG.md: no section "## v%s"' % version)
    if problems:
        raise ReleaseError('tag %s does not match the tree' % tag + ':' + '\n  ' + '\n  '.join(problems))
    out('release check: %s agrees with every version file and CHANGELOG.md' % tag)


def cmd_notes(root, tag, out=print):
    version = _tag_version(tag)
    cl = root / 'CHANGELOG.md'
    sec = section_of(read_text(cl), version) if cl.exists() else None
    if not sec:
        raise ReleaseError('CHANGELOG.md: no section "## v%s"' % version)
    out(sec.rstrip('\r\n'))


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for chunk in iter(lambda: f.read(1 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


def cmd_source_archive(root, tag, outdir, out=print):
    """outdir/rigpack-<tag>.tar.gz: git archive of the tag under the prefix rigpack-<tag>/, gzip header without time or name."""
    _tag_version(tag)
    git(root, 'rev-parse', '--verify', '--quiet', 'refs/tags/%s^{commit}' % tag)
    name = 'rigpack-%s' % tag
    tar = git(root, 'archive', '--format=tar', '--prefix=%s/' % name, 'refs/tags/%s' % tag)
    outdir.mkdir(parents=True, exist_ok=True)
    target = outdir / (name + '.tar.gz')
    with open(target, 'wb') as raw:
        with gzip.GzipFile(filename='', mode='wb', fileobj=raw, compresslevel=9, mtime=0) as gz:
            gz.write(tar)
    out('%s  %s' % (sha256_file(target), target.name))
    return target


def cmd_checksums(directory, out=print):
    files = sorted((p for p in directory.iterdir() if p.is_file() and p.name != 'SHA256SUMS'), key=lambda p: p.name)
    if not files:
        raise ReleaseError('checksums: %s holds no files' % directory)
    lines = ['%s  %s' % (sha256_file(p), p.name) for p in files]
    write_text(directory / 'SHA256SUMS', '\n'.join(lines) + '\n')
    out('SHA256SUMS: %d file(s)' % len(files))


def build_parser():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--root', type=Path, default=ROOT, help=argparse.SUPPRESS)
    sub = ap.add_subparsers(dest='cmd', required=True)
    b = sub.add_parser('bump')
    b.add_argument('version')
    b.add_argument('--dry-run', action='store_true')
    b.add_argument('--date')
    sub.add_parser('check').add_argument('tag')
    sub.add_parser('notes').add_argument('tag')
    s = sub.add_parser('source-archive')
    s.add_argument('tag')
    s.add_argument('--out', type=Path, required=True)
    sub.add_parser('checksums').add_argument('dir', type=Path)
    return ap


def commands():
    """The names of the commands the parser offers."""
    for action in build_parser()._actions:
        if getattr(action, 'choices', None) and action.dest == 'cmd':
            return sorted(action.choices)
    return []


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        if args.cmd == 'bump':
            cmd_bump(args.root, args.version, args.dry_run, args.date)
        elif args.cmd == 'check':
            cmd_check(args.root, args.tag)
        elif args.cmd == 'notes':
            cmd_notes(args.root, args.tag)
        elif args.cmd == 'source-archive':
            cmd_source_archive(args.root, args.tag, args.out)
        else:
            cmd_checksums(args.dir)
    except ReleaseError as e:
        print('release: %s' % e, file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
