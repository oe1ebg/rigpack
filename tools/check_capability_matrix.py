#!/usr/bin/env python3
"""Check a list of needed capability row IDs against the capability matrix (SPEC R19).

Usage:
  check_capability_matrix.py [--name LABEL] [--matrix PATH] --needs-file PATH
  check_capability_matrix.py [--name LABEL] [--matrix PATH] --needs-command PROGRAM [ARG ...]

Every argument after --needs-command belongs to the command, which runs without a shell. The need list may be private,
so no message carries the command, a path, the command's stderr or a token of the input. The output is the label, row
IDs, matrix status values and counts.

Exit codes: 0 every ID is covered, 1 an ID is unknown or not covered, 2 usage or input error.
"""
import argparse
import pathlib
import re
import subprocess
import sys

DEFAULT_MATRIX = pathlib.Path(__file__).resolve().parent.parent / 'docs' / 'CAPABILITIES.md'
DEFAULT_LABEL = 'unnamed'
SECTIONS = ('Files and documents', 'Radio protocols')
ID_TOKEN = re.compile(r'[A-Z]+[0-9]+')
COMMAND_FLAG = '--needs-command'
USAGE = ('usage: check_capability_matrix.py [--name LABEL] [--matrix PATH] '
         '(--needs-file PATH | --needs-command PROGRAM [ARG ...])')


class InputError(Exception):
    """A usage or input error. The message is a fixed text and never holds input."""


class _Parser(argparse.ArgumentParser):
    def error(self, message):
        # argparse's own message repeats arguments
        raise InputError(USAGE)


def table_rows(text, section):
    """Return the rows of the table in the '## <section>' part of the matrix, each as a list of cells."""
    body = text.split('## ' + section, 1)[1].split('\n## ', 1)[0]
    rows = []
    for line in body.splitlines():
        if line.startswith('|') and not line.startswith('| #') and not line.startswith('| ---'):
            rows.append([cell.strip() for cell in line.strip().strip('|').split(' | ')])
    return rows


def matrix_statuses(text):
    """Map each row ID of the files table and the protocols table to its Status cell (the last one)."""
    statuses = {}
    for section in SECTIONS:
        try:
            rows = table_rows(text, section)
        except IndexError:
            raise InputError('the matrix has no capability tables') from None
        for row in rows:
            statuses[row[0]] = row[-1]
    return statuses


def _read(path, what):
    try:
        return pathlib.Path(path).read_text(encoding='utf-8')
    except UnicodeError:
        raise InputError('input is not valid UTF-8') from None
    except (OSError, ValueError):
        raise InputError('the %s cannot be read' % what) from None


def _run(command):
    try:
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    except (OSError, ValueError):
        raise InputError('the command failed') from None
    if done.returncode != 0:
        raise InputError('the command failed')
    try:
        return done.stdout.decode('utf-8')
    except UnicodeError:
        raise InputError('input is not valid UTF-8') from None


def parse_needs(text):
    """Return the distinct row IDs of a need list in the order of first appearance."""
    tokens = text.split()
    if not tokens:
        raise InputError('the input holds no IDs (empty input)')
    if not all(ID_TOKEN.fullmatch(token) for token in tokens):
        raise InputError('bad token: the input holds a token that is not a row ID')
    return list(dict.fromkeys(tokens))


def _arguments(argv):
    command = None
    if COMMAND_FLAG in argv:
        at = argv.index(COMMAND_FLAG)
        argv, command = argv[:at], argv[at + 1:]
    parser = _Parser(prog='check_capability_matrix.py', usage=USAGE[len('usage: '):], allow_abbrev=False)
    parser.add_argument('--name', default=DEFAULT_LABEL)
    parser.add_argument('--matrix', default=str(DEFAULT_MATRIX))
    parser.add_argument('--needs-file')
    args = parser.parse_args(argv)
    # exactly one source; a command flag without a program is not a source
    if (args.needs_file is None) == (command is None) or command == []:
        raise InputError(USAGE)
    return args, command


def main(argv=None):
    try:
        args, command = _arguments(list(sys.argv[1:] if argv is None else argv))
        text = _read(args.needs_file, 'need file') if command is None else _run(command)
        needed = parse_needs(text)
        statuses = matrix_statuses(_read(args.matrix, 'matrix'))
    except InputError as error:
        print('error: %s' % error, file=sys.stderr)
        return 2
    unknown = 0
    not_covered = 0
    failures = []
    for ident in needed:
        if ident not in statuses:
            unknown += 1
            failures.append('unknown %s' % ident)
        elif statuses[ident] != 'covered':
            not_covered += 1
            failures.append('not-covered %s (%s)' % (ident, statuses[ident]))
    print('oracle %s: %d needed, %d covered, %d unknown, %d not covered'
          % (args.name, len(needed), len(needed) - len(failures), unknown, not_covered))
    for line in failures:
        print(line)
    return 1 if failures else 0


if __name__ == '__main__':
    sys.exit(main())
