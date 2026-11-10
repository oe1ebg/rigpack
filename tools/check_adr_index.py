#!/usr/bin/env python3
"""Check docs/adr/: every NNNN-*.md is listed in README.md, has a Status line and a Date line, every
'superseded by NNNN' points at an existing ADR, and every link in the index points at an existing file.
Works for any number of ADRs."""
import pathlib
import re
import sys

ADR = pathlib.Path(__file__).resolve().parents[1] / 'docs' / 'adr'
STATUS = re.compile(r'^\*\*Status:\*\*\s*(proposed|accepted|deprecated|superseded by (\d{4}))', re.M)
LINK = re.compile(r'\]\((\d{4}-[^)\s]+\.md)\)')


def check(adr=ADR):
    """Return (number of ADR files, list of problem lines)."""
    files = sorted(p for p in adr.glob('[0-9][0-9][0-9][0-9]-*.md') if p.name != '0000-template.md')
    index = (adr / 'README.md').read_text(encoding='utf-8')
    numbers = {p.name[:4] for p in files}
    problems = []
    for p in files:
        text = p.read_text(encoding='utf-8')
        if p.name not in index:
            problems.append('%s: not listed in docs/adr/README.md' % p.name)
        m = STATUS.search(text)
        if not m:
            problems.append('%s: missing "**Status:** proposed|accepted|deprecated|superseded by NNNN"' % p.name)
        elif m.group(2) and m.group(2) not in numbers:
            problems.append('%s: superseded by %s, which does not exist' % (p.name, m.group(2)))
        if not re.search(r'^\*\*Date:\*\*\s*\d{4}-\d{2}-\d{2}', text, re.M):
            problems.append('%s: missing "**Date:** YYYY-MM-DD"' % p.name)
    for name in LINK.findall(index):
        if not (adr / name).is_file():
            problems.append('README.md: lists %s, which does not exist' % name)
    return len(files), problems


def main():
    count, problems = check()
    for line in problems:
        print(line)
    print('ADR index: %d file(s), %d problem(s)' % (count, len(problems)))
    return 1 if problems else 0


if __name__ == '__main__':
    sys.exit(main())
