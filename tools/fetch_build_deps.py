#!/usr/bin/env python3
"""Fetch the pinned build-time dependencies of tools/build_deps.json into .cache/build-deps/.

    uv run tools/fetch_build_deps.py            fetch what is missing (entries not marked ci_only), verify every sha256
    uv run tools/fetch_build_deps.py --path mermaid   print the local path of one dependency (fetching it if needed)

A cached file is reused when its sha256 matches; a download whose sha256 differs is deleted and is an error.
"""
import argparse
import hashlib
import json
import pathlib
import sys
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEPS = json.loads((ROOT / 'tools' / 'build_deps.json').read_text(encoding='utf-8'))
CACHE = ROOT / '.cache' / 'build-deps'


def sha256(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def fetch(name):
    d = DEPS[name]
    p = CACHE / d['file']
    if p.is_file() and sha256(p) == d['sha256']:
        return p
    CACHE.mkdir(parents=True, exist_ok=True)
    tmp = p.with_suffix(p.suffix + '.part')
    with urllib.request.urlopen(d['url'], timeout=60) as r:
        tmp.write_bytes(r.read())
    got = sha256(tmp)
    if got != d['sha256']:
        tmp.unlink()
        raise SystemExit('%s: sha256 %s does not match the pin %s' % (d['url'], got, d['sha256']))
    tmp.replace(p)
    return p


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--path', metavar='NAME', help='print the local path of one dependency')
    a = ap.parse_args(argv)
    if a.path:
        print(fetch(a.path))
        return 0
    for name in sorted(k for k in DEPS if not k.startswith('_') and 'file' in DEPS[k] and not DEPS[k].get('ci_only')):
        print('%s %s: %s' % (name, DEPS[name]['version'], fetch(name).relative_to(ROOT)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
