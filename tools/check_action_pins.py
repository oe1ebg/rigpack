#!/usr/bin/env python3
"""Fail if any GitHub Actions `uses:` is not pinned as SPEC R17 requires.

Every action, GitHub-owned ones (`actions/*`, `github/*`) included, must be pinned to a full 40-hex commit
SHA with the version in a trailing comment:  uses: owner/repo@<sha> # v1.2.3
(the repository enforces SHA pinning and an allowlist of actions). Local actions (`./...`) and docker
actions are left alone. It checks `.github/**` and the staged workflows in `tools/release/` (ADR 0029).
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
USES = re.compile(r'^\s*-?\s*uses:\s*([^\s#]+)(\s*#.*)?\s*$')
SHA = re.compile(r'^[0-9a-f]{40}$')


def check(path):
    problems = []
    for n, line in enumerate(path.read_text(encoding='utf-8').splitlines(), 1):
        m = USES.match(line)
        if not m:
            continue
        ref, comment = m.group(1).strip('\'"'), m.group(2)
        if ref.startswith('./') or ref.startswith('docker://'):
            continue
        if '@' not in ref:
            problems.append((n, ref, 'no version at all'))
            continue
        version = ref.rsplit('@', 1)[1]
        if not SHA.match(version):
            problems.append((n, ref, 'action must be pinned to a full commit SHA'))
        elif not comment or not re.search(r'v?\d', comment):
            problems.append((n, ref, 'add the version as a trailing comment, e.g. "# v1.2.3"'))
    return problems


def workflow_files(root):
    files = []
    for folder, deep in ((root / '.github', True), (root / 'tools' / 'release', False)):
        for pattern in ('*.yml', '*.yaml'):
            files += sorted(folder.rglob(pattern) if deep else folder.glob(pattern))
    return files


def main(root=ROOT):
    bad = 0
    for path in workflow_files(root):
        for n, ref, why in check(path):
            print('%s:%d: %s: %s' % (path.relative_to(root), n, ref, why))
            bad += 1
    print('action pins: %d problem(s)' % bad)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
