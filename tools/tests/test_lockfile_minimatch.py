"""The lockfile must hold no minimatch below 11.0.10 (GHSA-g3hv-75wg-m249, GHSA-3924-r96c-gp9w)."""
import pathlib
import re

LOCKFILE = pathlib.Path(__file__).resolve().parents[2] / 'pnpm-lock.yaml'
MINIMUM = (11, 0, 10)
# package keys ('minimatch@10.2.6:') and resolved references ('minimatch: 10.2.6',
# 'minimatch@10.2.6' inside a snapshot key or a dependency line)
KEY = re.compile(r'''(?<![\w@/.-])minimatch@(\d+)\.(\d+)\.(\d+)''')
REF = re.compile(r'''^\s*'?minimatch'?:\s*'?(\d+)\.(\d+)\.(\d+)''', re.MULTILINE)


def minimatch_versions(text):
    found = set()
    for m in KEY.finditer(text):
        found.add(tuple(int(g) for g in m.groups()))
    for m in REF.finditer(text):
        found.add(tuple(int(g) for g in m.groups()))
    return found


def too_old(text):
    return sorted(v for v in minimatch_versions(text) if v < MINIMUM)


def test_helper_rejects_old_and_accepts_new():
    assert too_old("  minimatch@10.2.6:\n    resolution: {}\n") == [(10, 2, 6)]
    assert too_old("  minimatch@11.0.9:\n") == [(11, 0, 9)]
    assert too_old("  minimatch@11.0.10:\n") == []
    assert too_old("      minimatch: 10.2.6\n") == [(10, 2, 6)]
    assert too_old("      minimatch: 11.0.9\n") == [(11, 0, 9)]
    assert too_old("      minimatch: 11.0.10\n") == []


def test_lockfile_has_no_vulnerable_minimatch():
    text = LOCKFILE.read_text(encoding='utf-8')
    versions = minimatch_versions(text)
    assert versions, 'no minimatch entry found: the lockfile format may have changed'
    assert too_old(text) == []
