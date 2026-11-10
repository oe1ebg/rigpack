#!/usr/bin/env python3
"""Block a commit that adds real radio data, vendor material or captures to THIS repository (AGENTS.md, "Data policy").

rigpack holds no facts about real radios, so this check is generic. A file is refused when:

  1. its extension marks a radio image, a capture or vendor material (IMAGE_EXTENSIONS), or it sits in a directory
     that holds such files (BLOCKED_DIRECTORIES);
  2. it is a JSON or YAML radio document: a top-level `radio` key with a text value, plus a `source` key;
  3. it is a binary file (NUL bytes in the first 8 KiB, at least MIN_BINARY_BYTES long) that is not a known media
     format (images, fonts) and not covered by the exceptions below;
  4. it matches an extra signature (see below).

Files under conformance/ are skipped: their MANIFEST check covers them (they are synthetic).

Extra signatures: a product or the owner can add radio-specific facts without putting them in this repository. Set
RIGPACK_EXTRA_SIGNATURES to the path of a JSON file, or leave it unset and keep the file as .local/signatures.json
(git-ignored). The file is an object with optional lists:

    {"extensions": [".xyz"],
     "signatures": [{"name": "label", "offset": 0, "hex": "deadbeef", "sizes": [1024, 2048]}]}

A signature matches when the bytes at `offset` equal `hex` and, if `sizes` is given, the file has one of those
sizes. rigpack ships no signatures.

    check_no_radio_data.py --staged        the files in the git index (the pre-commit hook)
    check_no_radio_data.py --tracked       every tracked file (a one-off audit)
    check_no_radio_data.py FILE...         the named files
"""
import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SKIP_PREFIXES = ('conformance/',)
IMAGE_EXTENSIONS = frozenset((
    '.img', '.bin', '.dat', '.csv', '.pcap', '.pcapng',
    '.exe', '.msi', '.dll', '.dylib', '.jar', '.pdf', '.7z', '.deb',
))
BLOCKED_DIRECTORIES = ('captures/', 'backups/', 'extracted/', 'decompiled/')
MAX_DOCUMENT_BYTES = 64 * 1024 * 1024   # larger files are not parsed as JSON or YAML
MIN_BINARY_BYTES = 1024
MEDIA_MAGIC = (
    b'\x89PNG\r\n\x1a\n', b'\xff\xd8\xff', b'GIF87a', b'GIF89a', b'wOFF', b'wOF2', b'\x00\x01\x00\x00\x00',
    b'OTTO', b'\x00\x00\x01\x00', b'RIFF',
)


class Extra:
    """Extra signatures from the environment or from .local/signatures.json."""

    def __init__(self, extensions=(), signatures=()):
        self.extensions = frozenset(e.lower() for e in extensions)
        self.signatures = tuple(signatures)

    @classmethod
    def load(cls, root=ROOT, environ=None):
        environ = os.environ if environ is None else environ
        given = environ.get('RIGPACK_EXTRA_SIGNATURES')
        path = pathlib.Path(given) if given else pathlib.Path(root) / '.local' / 'signatures.json'
        if not path.is_file():
            if given:
                raise SystemExit('RIGPACK_EXTRA_SIGNATURES names %s, which is not a file' % path)
            return cls()
        data = json.loads(path.read_text(encoding='utf-8'))
        sigs = [{'name': s['name'], 'offset': int(s.get('offset', 0)), 'bytes': bytes.fromhex(s['hex']),
                 'sizes': set(s.get('sizes', []))} for s in data.get('signatures', [])]
        return cls(data.get('extensions', []), sigs)


def detect_binary(data, extra):
    """What a binary file is, as text, or None for an ordinary file."""
    for sig in extra.signatures:
        at, want = sig['offset'], sig['bytes']
        if data[at:at + len(want)] == want and (not sig['sizes'] or len(data) in sig['sizes']):
            return 'matches the extra signature %s' % sig['name']
    if len(data) >= MIN_BINARY_BYTES and b'\0' in data[:8192] and not data.startswith(MEDIA_MAGIC):
        return 'binary file of %d bytes (possible radio image)' % len(data)
    return None


def detect_document(data):
    """'json' or 'yaml' when `data` is a radio document (top-level `radio` text plus `source`), else None."""
    if len(data) > MAX_DOCUMENT_BYTES or b'radio' not in data:
        return None
    try:
        text = data.decode('utf-8')
    except UnicodeDecodeError:
        return None
    parsers = []
    if text.lstrip().startswith(('{', '[')):
        parsers.append(('json', json.loads))
    try:
        import yaml
        parsers.append(('yaml', yaml.safe_load))
    except ImportError:  # pragma: no cover - pyyaml is a dependency of the tools
        pass
    for kind, parse in parsers:
        try:
            doc = parse(text)
        except Exception:  # not that language
            continue
        if isinstance(doc, dict) and isinstance(doc.get('radio'), str) and 'source' in doc:
            return kind
    return None


def classify(name, data, extra):
    """Why the file is refused, as text, or None for an ordinary file."""
    low = name.lower()
    suffix = pathlib.PurePosixPath(low).suffix
    if suffix in IMAGE_EXTENSIONS or suffix in extra.extensions:
        return 'radio image, capture or vendor file by extension %s' % suffix
    if any('/' + d in '/' + low for d in BLOCKED_DIRECTORIES):
        return 'file in a directory for captures, backups or vendor material'
    binary = detect_binary(data, extra)
    if binary:
        return binary
    document = detect_document(data)
    return 'radio %s document' % document if document else None


def check_files(items, extra):
    """items: (name, bytes). Returns the lines to print for the refused ones."""
    hits = []
    for name, data in items:
        if name.startswith(SKIP_PREFIXES):
            continue
        why = classify(name, data, extra)
        if why:
            hits.append('%s: %s (real radio data must not be committed to this repository)' % (name, why))
    return hits


def _git(*args):
    return subprocess.run(['git', *args], check=True, capture_output=True, cwd=ROOT).stdout


def staged_items():
    names = _git('diff', '--cached', '--name-only', '--diff-filter=ACM', '-z').decode('utf-8').split('\0')
    return [(n, _git('show', ':' + n)) for n in names if n]


def tracked_items():
    names = _git('ls-files', '-z').decode('utf-8').split('\0')
    items = []
    for n in names:
        try:
            items.append((n, (ROOT / n).read_bytes()))
        except OSError:
            pass
    return items


def main(argv):
    extra = Extra.load()
    if argv == ['--staged']:
        items = staged_items()
    elif argv == ['--tracked']:
        items = tracked_items()
    elif argv and not argv[0].startswith('--'):
        items = [(a, pathlib.Path(a).read_bytes()) for a in argv]
    else:
        print(__doc__, file=sys.stderr)
        return 2
    hits = check_files(items, extra)
    for h in hits:
        print(h)
    print('radio data: %d file(s) refused of %d checked' % (len(hits), len(items)))
    return 1 if hits else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
