#!/usr/bin/env python3
"""Run the pinned betterleaks secret scanner in one of three modes and report findings without their values.

    uv run tools/check_secrets.py [--tree | --staged | --history] [extra betterleaks flags]

    --tree      (default) the tracked files, working-tree contents, copied to a temporary folder (`betterleaks dir`)
    --staged    the staged changes (`betterleaks git <root> --staged`)
    --history   every commit of every ref (`betterleaks git <root> --log-opts=--all`)

Only the `dir` and `git` subcommands are allowed.

The wrapper always redacts, never validates and never lets a flag show or send values (see REFUSED). Its config is built in
memory: the tracked `.betterleaks.toml` plus one rule per RIGPACK_DENY_LIST pattern (split like tools/check_deny_list.py),
passed to the child only through BETTERLEAKS_CONFIG_TOML. Output is `rule-id file:line` per finding and a count. Exit: 0 no
findings, 1 findings, 2 refusal or tool error. No message carries a pattern, a matched value or config text.
"""
import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

SCRIPT_ROOT = pathlib.Path(__file__).resolve().parents[1]
CONFIG_NAME = '.betterleaks.toml'
CONFIG_VARS = ('BETTERLEAKS_CONFIG', 'GITLEAKS_CONFIG', 'GITLEAKS_CONFIG_TOML')
REFUSED = ('--validation', '--diagnostics', '--diagnostics-dir', '--unsafe-auto-load-config', '--config', '-c',
           '--baseline-path', '-b', '--ignore-gitleaks-allow', '--verbose', '-v', '--match-context', '--report-template',
           '--experiments', '--redact', '-f', '--report-format', '-r', '--report-path', '--trust-local-git-config',
           '--pre-commit')
SUBCOMMANDS = ('dir', 'git')
FIXED = ['--redact=100', '--no-banner', '--no-color']


def deny_patterns(raw=None):
    """The patterns of RIGPACK_DENY_LIST, split on a newline or | and stripped (the same as check_deny_list.patterns)."""
    raw = os.environ.get('RIGPACK_DENY_LIST', '') if raw is None else raw
    return [p.strip() for p in re.split(r'[\n|]', raw) if p.strip()]


def toml_string(text):
    """A TOML basic string for any text."""
    out = []
    for ch in text:
        if ch == '\\':
            out.append('\\\\')
        elif ch == '"':
            out.append('\\"')
        elif ch == '\n':
            out.append('\\n')
        elif ch == '\r':
            out.append('\\r')
        elif ch == '\t':
            out.append('\\t')
        elif ord(ch) < 0x20 or ord(ch) == 0x7F:
            out.append('\\u%04X' % ord(ch))
        else:
            out.append(ch)
    return '"%s"' % ''.join(out)


def build_config(tracked, patterns, skip=()):
    """The tracked config text followed by one [[rules]] table per deny pattern (neutral description).

    A rule keeps its 1-based number from the pattern list; the numbers in `skip` are left out (numbers are not compacted)."""
    parts = [tracked if tracked.endswith('\n') or not tracked else tracked + '\n']
    for n, p in enumerate(patterns, 1):
        if n in skip:
            continue
        parts.append('\n[[rules]]\nid = "deny-%d"\ndescription = "Deny-list rule %d"\nregex = %s\n'
                     % (n, n, toml_string('(?i)' + p)))
    return ''.join(parts)


def refused(extras, mode_sub):
    """The refused flag or subcommand an extra argument names, or None."""
    for i, a in enumerate(extras):
        if not a.startswith('-'):
            if i == 0 and a == mode_sub:
                continue
            if i == 0:
                return 'subcommand ' + (a if a in ('stdin', 'validate', 'github', 'gitlab', 'huggingface', 's3') else '(other)')
            continue
        for f in REFUSED:
            if a == f or a.startswith(f):
                return 'flag ' + f
    return None


def repo_root():
    r = subprocess.run(['git', 'rev-parse', '--show-toplevel'], capture_output=True, text=True, encoding='utf-8')
    return pathlib.Path(r.stdout.strip()) if r.returncode == 0 and r.stdout.strip() else None


def read_tracked_config(root):
    for base in (root, SCRIPT_ROOT):
        if base is not None and (base / CONFIG_NAME).is_file():
            return (base / CONFIG_NAME).read_text(encoding='utf-8')
    return None


def tracked_files(root):
    out = subprocess.run(['git', 'ls-files', '-z'], cwd=root, check=True, capture_output=True).stdout
    return [f for f in out.decode('utf-8', errors='surrogateescape').split('\0') if f]


def copy_tracked(root, dest):
    for rel in tracked_files(root):
        src = pathlib.Path(root) / rel
        if not src.is_file():
            continue
        target = pathlib.Path(dest) / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, target)


def relative(file, tree):
    """The repository-relative path of a reported file."""
    def norm(text):
        return str(text).replace('\\', '/')

    def resolved(text):
        try:
            return norm(pathlib.Path(text).resolve())
        except (OSError, ValueError, RuntimeError):
            return norm(text)

    f = norm(file)
    if tree:
        trees = {norm(tree).rstrip('/'), resolved(tree).rstrip('/')}
        files = [f]
        if f not in ('', '.') and not f.startswith('..'):
            files.append(resolved(file))
        for cand in trees:
            for g in files:
                if cand and g.startswith(cand + '/'):
                    return g[len(cand) + 1:]
    return f


CONFIG_ERROR = 'unable to load config'


def read_report(report, tree):
    """The (rule, file, line) rows of a report file, or None when it is missing or not valid."""
    try:
        findings = json.loads(report.read_text(encoding='utf-8'))
        if not isinstance(findings, list):
            return None
        return [(str(f['RuleID']), relative(f['File'], tree), int(f['StartLine'])) for f in findings]
    except (OSError, ValueError, KeyError, TypeError):
        return None


def bad_deny_rule(text, count, skipped):
    """The number of the one invalid deny rule a config-load error names, or None (never echoes the text)."""
    if 'invalid regex' not in text:
        return None
    ids = {int(n) for n in re.findall(r'deny-(\d+)', text)}
    if len(ids) != 1:
        return None
    n = ids.pop()
    return n if 1 <= n <= count and n not in skipped else None


def fail(msg):
    print('secret scan: ' + msg, file=sys.stderr)
    return 2


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0], allow_abbrev=False)
    g = ap.add_mutually_exclusive_group()
    g.add_argument('--tree', dest='mode', action='store_const', const='tree')
    g.add_argument('--staged', dest='mode', action='store_const', const='staged')
    g.add_argument('--history', dest='mode', action='store_const', const='history')
    a, extras = ap.parse_known_args(sys.argv[1:] if argv is None else argv)
    mode = a.mode or 'tree'
    sub = {'staged': 'git', 'tree': 'dir', 'history': 'git'}[mode]
    bad = refused(extras, sub)
    if bad:
        return fail('refused %s' % bad)
    extras = extras[1:] if extras and extras[0] == sub else extras

    exe = shutil.which('betterleaks')
    if not exe:
        return fail('betterleaks not found on PATH (install it with `just dev-tools`)')
    root = repo_root()
    if root is None:
        return fail('not inside a git repository')
    tracked = read_tracked_config(root)
    if tracked is None:
        return fail('the tracked config %s is missing' % CONFIG_NAME)
    pats = deny_patterns()
    if not pats:
        print('secret scan: deny rules skipped (RIGPACK_DENY_LIST is empty or not set)')
    env = {k: v for k, v in os.environ.items() if k not in CONFIG_VARS and k != 'RIGPACK_DENY_LIST'}
    skipped = set()

    work = pathlib.Path(tempfile.mkdtemp(prefix='rigpack-secrets-'))
    tree = None
    try:
        report = work / 'report.json'
        if mode == 'staged':
            head = ['git', str(root), '--staged']
        elif mode == 'tree':
            tree = work / 'tree'
            tree.mkdir()
            copy_tracked(root, tree)
            head = ['dir', str(tree)]
        else:
            head = ['git', str(root), '--log-opts=--all']
        cmd = [exe] + head + FIXED + ['-f', 'json', '-r', str(report)] + extras
        rows = None
        for _ in range(len(pats) + 1):
            env['BETTERLEAKS_CONFIG_TOML'] = build_config(tracked, pats, skipped)
            report.unlink(missing_ok=True)
            try:
                r = subprocess.run(cmd, cwd=root, env=env, stdin=subprocess.DEVNULL, capture_output=True)
            except OSError:
                return fail('betterleaks could not be started')
            rows = read_report(report, tree)
            if rows is None and r.returncode != 0 and CONFIG_ERROR in r.stderr.decode('utf-8', errors='replace'):
                n = bad_deny_rule(r.stderr.decode('utf-8', errors='replace'), len(pats), skipped)
                if n is None:
                    return fail('betterleaks could not load its config')
                skipped.add(n)
                print('secret scan: deny rule %d skipped (betterleaks cannot compile it; check_deny_list.py still enforces it)'
                      % n)
                continue
            break
        else:
            return fail('betterleaks could not load its config')
        if rows is None:
            if r.returncode not in (0, 1):
                return fail('betterleaks exited with code %d' % r.returncode)
            return fail('the report is missing or not valid')
        if r.returncode not in (0, 1):
            return fail('betterleaks exited with code %d' % r.returncode)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    for rule, file, line in rows:
        print('%s %s:%d' % (rule, file, line))
    print('secret scan: %d finding(s)' % len(rows))
    return 1 if rows else 0


if __name__ == '__main__':
    sys.exit(main())
