#!/usr/bin/env python3
"""Refuse committed test output and tracked paths that are too long (docs/DEVELOPMENT.md, "Tracked paths").

A product that pins the kit as a cargo git dependency gets the whole tree checked out. On Windows without long-path
support, a path of the kit plus cargo's checkout prefix must stay below 260 characters, so a tracked path may not exceed
MAX_PATH_LENGTH characters. Test output (vitest, Playwright, coverage, pytest caches) is generated, so it is never tracked.

A path is refused when:

  1. one of its folders is named .vitest, test-results, playwright-report or coverage (OUTPUT_FOLDERS), or it is below a
     .pytest_cache folder;
  2. its length, counted in characters of the repository-relative path with forward slashes, exceeds MAX_PATH_LENGTH.

    check_tracked_paths.py --staged        the files in the git index (a pre-commit hook)
    check_tracked_paths.py --tracked       every tracked file (the runbook)
    check_tracked_paths.py PATH...         the named paths, without consulting git
"""
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
MAX_PATH_LENGTH = 150
OUTPUT_FOLDERS = frozenset(('.vitest', 'test-results', 'playwright-report', 'coverage'))
OUTPUT_TREES = frozenset(('.pytest_cache',))


def classify(path):
    """The reasons why the path is refused, as a list of text (empty for an ordinary path)."""
    path = path.replace('\\', '/')
    reasons = []
    folders = path.split('/')[:-1]
    found = [f for f in folders if f in OUTPUT_FOLDERS or f in OUTPUT_TREES]
    if found:
        reasons.append('test output (folder %s)' % found[0])
    if len(path) > MAX_PATH_LENGTH:
        reasons.append('path of %d characters exceeds the limit of %d' % (len(path), MAX_PATH_LENGTH))
    return reasons


def check_paths(paths):
    """Returns the lines to print for the refused paths."""
    hits = []
    for path in paths:
        for why in classify(path):
            hits.append('%s: %s' % (path, why))
    return hits


def _git(*args):
    return subprocess.run(['git', *args], check=True, capture_output=True, cwd=ROOT).stdout.decode('utf-8')


def staged_paths():
    return [n for n in _git('diff', '--cached', '--name-only', '--diff-filter=ACM', '-z').split('\0') if n]


def tracked_paths():
    return [n for n in _git('ls-files', '-z').split('\0') if n]


def main(argv):
    if argv == ['--staged']:
        paths = staged_paths()
    elif argv == ['--tracked']:
        paths = tracked_paths()
    elif argv and not argv[0].startswith('--'):
        paths = list(argv)
    else:
        print(__doc__, file=sys.stderr)
        return 2
    hits = check_paths(paths)
    for h in hits:
        print(h)
    print('tracked paths: %d refused of %d checked' % (len(hits), len(paths)))
    return 1 if hits else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
