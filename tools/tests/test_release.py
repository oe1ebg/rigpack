"""tools/release.py: version places, bump, check, notes, source-archive, checksums (SPEC R16, R17, ADR 0029).

Every test works in a temporary git repository made at run time; the real checkout is only read.
"""
import hashlib
import importlib.util
import json
import pathlib
import re
import shutil
import subprocess
import tarfile

import pytest

REAL = pathlib.Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('release', REAL / 'tools' / 'release.py')
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)

TRACKED = ['Cargo.toml', 'Cargo.lock', 'package.json', 'packages/rigpack-js/package.json', 'pyproject.toml', 'uv.lock',
           'products/testkit/py/pyproject.toml', 'products/testkit/py/uv.lock', 'CHANGELOG.md']


def git(root, *args):
    r = subprocess.run(['git', '-C', str(root)] + list(args), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                       text=True, encoding='utf-8')
    assert r.returncode == 0, r.stderr
    return r.stdout


def commit(root, message, date='2026-01-01T00:00:00+00:00'):
    env_args = ['-c', 'commit.gpgsign=false', '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid']
    r = subprocess.run(['git', '-C', str(root)] + env_args + ['commit', '--allow-empty', '-q', '-m', message,
                                                              '--date', date],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding='utf-8')
    assert r.returncode == 0, r.stderr


def copy_real(root):
    for rel in TRACKED:
        dst = root / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(REAL / rel, dst)
    text = (REAL / 'Cargo.toml').read_text(encoding='utf-8')
    members = re.findall(r'"([^"]+)"', re.search(r'^members\s*=\s*\[([^\]]*)\]', text, re.M).group(1))
    for m in members:
        dst = root / m / 'Cargo.toml'
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(REAL / m / 'Cargo.toml', dst)


@pytest.fixture
def repo(tmp_path):
    root = tmp_path / 'repo'
    root.mkdir()
    copy_real(root)
    git(root, 'init', '-q')
    git(root, 'config', 'user.name', 'Test')
    git(root, 'config', 'user.email', 'test@example.invalid')
    git(root, 'config', 'commit.gpgsign', 'false')
    git(root, 'config', 'tag.gpgsign', 'false')
    git(root, 'add', '-A')
    commit(root, 'chore: start')
    return root


def snapshot(root):
    return {p.relative_to(root).as_posix():p.read_bytes() for p in sorted(root.rglob('*')) if p.is_file() and '.git' not in p.parts}


def run(root, *args):
    return release.main(['--root', str(root)] + list(args))


def current(root):
    return next(iter(release.read_versions(root).values()))


# --- REQ-1 -------------------------------------------------------------------------------------------------------

def test_the_real_checkout_agrees_on_one_version():
    versions = release.read_versions(REAL)
    assert len(set(versions.values())) == 1, versions
    labels = set(versions)
    assert {'Cargo.toml', 'package.json', 'packages/rigpack-js/package.json',
            'products/testkit/py/pyproject.toml'} <= labels
    assert any(label.startswith('Cargo.lock:rigpack-spec') for label in labels)
    assert 'products/testkit/py/uv.lock:rigpack-testkit' in labels
    assert 'pyproject.toml' not in labels and 'uv.lock' not in ' '.join(labels).replace('products/testkit/py/uv.lock', '')


def test_the_tool_names_no_product_paths_of_another_repository():
    text = (REAL / 'tools' / 'release.py').read_text(encoding='utf-8')
    assert 'apps/' not in text and '-py/' not in text.replace('testkit/py/', '')


def test_bump_sets_every_place_and_touches_nothing_else(repo):
    before = snapshot(repo)
    assert run(repo, 'bump', '9.8.7', '--date', '2030-01-02') == 0
    after = snapshot(repo)
    changed = sorted(k for k in after if after[k] != before[k])
    members = release.workspace_crates(repo)
    assert changed == sorted(['Cargo.toml', 'Cargo.lock', 'package.json', 'packages/rigpack-js/package.json',
                              'products/testkit/py/pyproject.toml', 'products/testkit/py/uv.lock', 'CHANGELOG.md'])
    assert set(release.read_versions(repo).values()) == {'9.8.7'}
    assert members
    assert after['pyproject.toml'] == before['pyproject.toml']
    assert after['uv.lock'] == before['uv.lock']
    for rel in ('package.json', 'packages/rigpack-js/package.json'):
        assert json.loads(after[rel].decode('utf-8'))['version'] == '9.8.7'
    # only the version lines differ
    for rel in changed:
        if rel == 'CHANGELOG.md':
            continue
        old, new = before[rel].decode('utf-8').splitlines(), after[rel].decode('utf-8').splitlines()
        assert len(old) == len(new)
        diff = [(a, b) for a, b in zip(old, new) if a != b]
        assert diff and all('version' in a and '9.8.7' in b for a, b in diff), rel


def test_other_lock_entries_keep_their_version(repo):
    lock = repo / 'Cargo.lock'
    text = lock.read_text(encoding='utf-8')
    external = [line for line in text.splitlines() if line.startswith('version = ')]
    assert run(repo, 'bump', '9.8.7') == 0
    new = lock.read_text(encoding='utf-8').splitlines()
    kept = [line for line in new if line.startswith('version = ') and line != 'version = "9.8.7"']
    assert kept and len(kept) < len(external)


def test_crlf_line_endings_are_kept(repo):
    p = repo / 'package.json'
    p.write_bytes(p.read_bytes().replace(b'\n', b'\r\n'))
    assert run(repo, 'bump', '9.8.7') == 0
    data = p.read_bytes()
    assert b'\r\n' in data and b'\n' not in data.replace(b'\r\n', b'')
    assert json.loads(data.decode('utf-8'))['version'] == '9.8.7'


# --- REQ-2 -------------------------------------------------------------------------------------------------------

def test_bump_refuses_bad_inputs_and_changes_no_file(repo, capsys):
    cur = current(repo)
    before = snapshot(repo)
    for bad in (cur, '0.0.1', 'abc', '1.2', '01.2.3', '1.2.3-rc1'):
        assert run(repo, 'bump', bad) == 1, bad
        assert 'release:' in capsys.readouterr().err
    assert snapshot(repo) == before


def test_bump_refuses_disagreeing_places(repo, capsys):
    p = repo / 'packages/rigpack-js/package.json'
    p.write_text(p.read_text(encoding='utf-8').replace('"version": "%s"' % current(repo), '"version": "0.0.5"', 1),
                 encoding='utf-8')
    before = snapshot(repo)
    assert run(repo, 'bump', '9.0.0') == 1
    err = capsys.readouterr().err
    assert 'disagree' in err and 'packages/rigpack-js/package.json' in err
    assert snapshot(repo) == before


def test_bump_refuses_a_version_the_changelog_has(repo, capsys):
    p = repo / 'CHANGELOG.md'
    p.write_text(p.read_text(encoding='utf-8') + '\n## v9.0.0 - 2030-01-01\n\nx\n', encoding='utf-8')
    before = snapshot(repo)
    assert run(repo, 'bump', '9.0.0') == 1
    assert 'already has a section' in capsys.readouterr().err
    assert snapshot(repo) == before


def test_bump_refuses_a_malformed_date(repo, capsys):
    before = snapshot(repo)
    assert run(repo, 'bump', '9.0.0', '--date', 'tomorrow') == 1
    assert snapshot(repo) == before


def test_numeric_comparison_makes_0_10_0_higher_than_0_9_0(repo):
    assert run(repo, 'bump', '0.9.0') == 0
    assert run(repo, 'bump', '0.10.0') == 0
    assert current(repo) == '0.10.0'
    assert run(repo, 'bump', '0.9.5') == 1


def test_the_section_groups_the_commits_since_the_last_tag(repo):
    commit(repo, 'feat: old feature')
    git(repo, 'tag', 'v0.0.1')
    commit(repo, 'feat(codec): add thing')
    commit(repo, 'fix(io): repair thing')
    commit(repo, 'feat(proto)!: reshape thing')
    commit(repo, 'docs: explain\n\nBREAKING CHANGE: the docs moved')
    commit(repo, 'chore(release): v0.0.1')
    git(repo, 'checkout', '-q', '-b', 'side')
    commit(repo, 'fix: side fix')
    git(repo, 'checkout', '-q', '-')
    r = subprocess.run(['git', '-C', str(repo), '-c', 'commit.gpgsign=false', '-c', 'user.name=Test',
                        '-c', 'user.email=test@example.invalid', 'merge', '--no-ff', '-q', 'side', '-m', 'Merge branch side'],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding='utf-8')
    assert r.returncode == 0, r.stderr
    assert run(repo, 'bump', '9.0.0', '--date', '2030-01-02') == 0
    text = (repo / 'CHANGELOG.md').read_text(encoding='utf-8')
    section = release.section_of(text, '9.0.0')
    assert section.startswith('## v9.0.0 - 2030-01-02\n')
    assert '### Features' in section and '### Fixes' in section and '### Documentation' in section
    assert '**codec:** add thing' in section
    assert '**io:** repair thing' in section
    assert 'BREAKING: reshape thing' in section
    assert 'BREAKING: explain' in section
    assert 'side fix' in section
    assert 'old feature' not in section
    assert 'Merge branch' not in section
    assert 'chore(release)' not in section and 'v0.0.1' not in section.replace('## v9.0.0', '')
    assert section.index('### Features') < section.index('### Fixes') < section.index('### Documentation')
    # short hashes
    assert re.search(r'\([0-9a-f]{4,}\)', section)


def test_an_empty_range_says_so(repo):
    git(repo, 'tag', 'v0.0.1')
    assert run(repo, 'bump', '9.0.0') == 0
    assert 'No changes recorded.' in (repo / 'CHANGELOG.md').read_text(encoding='utf-8')


def test_without_a_tag_all_commits_count(repo):
    commit(repo, 'fix: first fix')
    assert run(repo, 'bump', '9.0.0') == 0
    text = (repo / 'CHANGELOG.md').read_text(encoding='utf-8')
    assert 'first fix' in text and 'start' in text


def test_a_newer_section_goes_above_older_ones(repo):
    assert run(repo, 'bump', '9.0.0', '--date', '2030-01-01') == 0
    assert run(repo, 'bump', '9.1.0', '--date', '2030-02-01') == 0
    text = (repo / 'CHANGELOG.md').read_text(encoding='utf-8')
    assert text.index('## v9.1.0') < text.index('## v9.0.0')
    assert text.startswith('# Changelog\n')


def test_dry_run_changes_nothing_and_prints_the_section(repo, capsys):
    commit(repo, 'feat: something new')
    before = snapshot(repo)
    assert run(repo, 'bump', '9.0.0', '--dry-run', '--date', '2030-01-02') == 0
    out = capsys.readouterr().out
    assert '## v9.0.0 - 2030-01-02' in out and 'something new' in out
    assert snapshot(repo) == before


def test_bump_never_commits_or_tags(repo):
    head = git(repo, 'rev-parse', 'HEAD')
    tags = git(repo, 'tag')
    assert run(repo, 'bump', '9.0.0') == 0
    assert git(repo, 'rev-parse', 'HEAD') == head and git(repo, 'tag') == tags
    status = git(repo, 'status', '--porcelain')
    assert ' M Cargo.toml' in status and ' M CHANGELOG.md' in status
    assert '??' not in status


# --- REQ-3 -------------------------------------------------------------------------------------------------------

def test_check_passes_on_an_agreeing_tree(repo, capsys):
    assert run(repo, 'bump', '9.0.0') == 0
    assert run(repo, 'check', 'v9.0.0') == 0
    assert run(repo, 'check', 'v9.0.1') == 1


def test_check_names_the_place_that_disagrees(repo, capsys):
    assert run(repo, 'bump', '9.0.0') == 0
    capsys.readouterr()
    for rel, needle in (('products/testkit/py/uv.lock', 'uv.lock:rigpack-testkit'), ('Cargo.lock', 'Cargo.lock:rigpack-spec'),
                        ('package.json', 'package.json')):
        p = repo / rel
        orig = p.read_text(encoding='utf-8')
        if rel == 'package.json':
            mutated = orig.replace('"version": "9.0.0"', '"version": "9.0.1"')
        elif rel == 'Cargo.lock':
            mutated = orig.replace('name = "rigpack-spec"\nversion = "9.0.0"', 'name = "rigpack-spec"\nversion = "9.0.1"')
        else:
            mutated = orig.replace('name = "rigpack-testkit"\nversion = "9.0.0"', 'name = "rigpack-testkit"\nversion = "9.0.1"')
        assert mutated != orig
        p.write_text(mutated, encoding='utf-8')
        assert run(repo, 'check', 'v9.0.0') == 1
        assert needle in capsys.readouterr().err
        p.write_text(orig, encoding='utf-8')
    assert run(repo, 'check', 'v9.0.0') == 0


def test_check_needs_a_changelog_section(repo, capsys):
    (repo / 'CHANGELOG.md').write_text('# Changelog\n', encoding='utf-8')
    cur = current(repo)
    assert run(repo, 'check', 'v' + cur) == 1
    assert 'CHANGELOG.md' in capsys.readouterr().err


def test_check_refuses_refs_that_are_not_release_tags(repo):
    for ref in ('main', 'v1.2', '1.2.3', 'v1.2.3-rc1', 'refs/tags/v1.2.3', 'v01.2.3'):
        assert run(repo, 'check', ref) == 1, ref
        assert run(repo, 'notes', ref) == 1, ref


def test_notes_prints_exactly_one_section(repo, capsys):
    assert run(repo, 'bump', '9.0.0', '--date', '2030-01-01') == 0
    assert run(repo, 'bump', '9.1.0', '--date', '2030-02-01') == 0
    capsys.readouterr()
    assert run(repo, 'notes', 'v9.0.0') == 0
    out = capsys.readouterr().out
    assert out.startswith('## v9.0.0 - 2030-01-01') and '9.1.0' not in out and '# Changelog' not in out
    assert run(repo, 'notes', 'v9.1.0') == 0
    assert capsys.readouterr().out.startswith('## v9.1.0')
    assert run(repo, 'notes', 'v7.7.7') == 1
    assert 'no section' in capsys.readouterr().err


def test_a_longer_version_is_not_the_same_section(repo):
    p = repo / 'CHANGELOG.md'
    p.write_text(p.read_text(encoding='utf-8') + '\n## v9.0.10 - 2030-01-01\n\nx\n', encoding='utf-8')
    assert release.section_of(p.read_text(encoding='utf-8'), '9.0.1') is None


# --- REQ-4 -------------------------------------------------------------------------------------------------------

def test_source_archive_is_deterministic_and_holds_the_tagged_tree(repo, tmp_path):
    git(repo, 'tag', 'v1.2.3')
    (repo / 'untracked.txt').write_text('not in the tag', encoding='utf-8')
    a, b = tmp_path / 'a', tmp_path / 'b'
    assert run(repo, 'source-archive', 'v1.2.3', '--out', str(a)) == 0
    commit(repo, 'feat: after the tag')
    assert run(repo, 'source-archive', 'v1.2.3', '--out', str(b)) == 0
    fa, fb = a / 'rigpack-v1.2.3.tar.gz', b / 'rigpack-v1.2.3.tar.gz'
    assert fa.read_bytes() == fb.read_bytes()
    raw = fa.read_bytes()
    assert raw[:2] == b'\x1f\x8b' and raw[3] == 0 and raw[4:8] == b'\0\0\0\0'  # no flags (no name), mtime 0
    with tarfile.open(fa, 'r:gz') as t:
        names = [m.name for m in t.getmembers() if m.name != 'pax_global_header']
    assert names and all(n == 'rigpack-v1.2.3' or n.startswith('rigpack-v1.2.3/') for n in names)
    assert 'rigpack-v1.2.3/Cargo.toml' in names and not any('untracked' in n for n in names)
    tracked = set(git(repo, 'ls-tree', '-r', '--name-only', 'v1.2.3').split())
    with tarfile.open(fa, 'r:gz') as t:
        files = {m.name[len('rigpack-v1.2.3/'):] for m in t.getmembers() if m.isfile() and m.name != 'pax_global_header'}
    assert files == tracked


def test_source_archive_refuses_a_missing_tag_and_a_wrong_form(repo, tmp_path, capsys):
    out = tmp_path / 'o'
    assert run(repo, 'source-archive', 'v9.9.9', '--out', str(out)) == 1
    assert run(repo, 'source-archive', 'main', '--out', str(out)) == 1
    assert run(repo, 'source-archive', 'v1.2', '--out', str(out)) == 1
    assert not out.exists() or not list(out.iterdir())


def test_checksums_are_sorted_idempotent_and_match_hashlib(tmp_path, capsys):
    d = tmp_path / 'd'
    d.mkdir()
    (d / 'b.bin').write_bytes(b'bee')
    (d / 'a.bin').write_bytes(b'ay')
    assert release.main(['checksums', str(d)]) == 0
    first = (d / 'SHA256SUMS').read_bytes()
    assert release.main(['checksums', str(d)]) == 0
    assert (d / 'SHA256SUMS').read_bytes() == first
    lines = first.decode('utf-8').splitlines()
    assert lines == ['%s  a.bin' % hashlib.sha256(b'ay').hexdigest(), '%s  b.bin' % hashlib.sha256(b'bee').hexdigest()]


def test_checksums_fail_for_an_empty_directory(tmp_path, capsys):
    d = tmp_path / 'e'
    d.mkdir()
    assert release.main(['checksums', str(d)]) == 1
    (d / 'SHA256SUMS').write_text('x\n', encoding='utf-8')
    assert release.main(['checksums', str(d)]) == 1


def test_the_parser_offers_exactly_the_five_commands():
    assert release.commands() == ['bump', 'check', 'checksums', 'notes', 'source-archive']


# --- REQ-9, REQ-10 -----------------------------------------------------------------------------------------------

def test_the_real_changelog_has_its_header_and_bump_adds_the_newest_section_first(repo):
    text = (REAL / 'CHANGELOG.md').read_text(encoding='utf-8')
    assert text.startswith('# Changelog\n') and 'release.py bump' in text
    header, sep, older = text.partition('\n## v')
    assert run(repo, 'bump', '9.0.0', '--date', '2030-01-01') == 0
    new = (repo / 'CHANGELOG.md').read_text(encoding='utf-8')
    assert new.startswith(header.rstrip('\n') + '\n\n## v9.0.0 - 2030-01-01\n')
    if sep:
        assert new.endswith(sep + older)


def _section(*subjects):
    """The CHANGELOG section of commits given newest first as (subject) or (subject, body); hashes are h0, h1, ..."""
    commits = []
    for i, s in enumerate(subjects):
        subject, body = s if isinstance(s, tuple) else (s, '')
        commits.append(('h%d' % i, subject, body))
    return release.changelog_section('9.0.0', commits, '2030-01-01')


def _lines(section):
    return [x for x in section.split('\n') if x.startswith('- ')]


def test_round_suffixes_collapse_into_one_line():
    s = _section('feat(x): add y (round 3)', 'feat(x): add y (round 2)', 'feat(x): add y')
    assert _lines(s) == ['- **x:** add y (h0)']
    assert '(round' not in s
    assert _lines(_section('tidy things (round 4)')) == ['- tidy things (h0)']
    assert _lines(_section('feat: add y (round 2) more')) == ['- add y (round 2) more (h0)']


def test_repeated_subjects_keep_the_newest_hash_and_position():
    assert _lines(_section('fix(io): repair z', 'fix(io): repair z', 'fix(io): repair z')) == ['- **io:** repair z (h0)']
    assert _lines(_section('fix: a (round 2)', 'fix: b', 'fix: a')) == ['- a (h0)', '- b (h1)']
    assert _lines(_section('fix: b', 'fix: a', 'fix: b')) == ['- b (h0)', '- a (h1)']


def test_other_differences_stay_separate_lines():
    assert len(_lines(_section('feat(a): add y', 'feat(b): add y'))) == 2
    s = _section('feat: add y', 'fix: add y')
    assert s.index('### Features') < s.index('### Fixes') and len(_lines(s)) == 2
    assert len(_lines(_section('feat: add y', 'feat: add y2'))) == 2


def test_a_breaking_commit_makes_the_collapsed_line_breaking():
    assert _lines(_section('feat(p)!: reshape (round 2)', 'feat(p): reshape')) == ['- **p:** BREAKING: reshape (h0)']
    assert _lines(_section('feat(p): reshape (round 2)', 'feat(p): reshape')) == ['- **p:** reshape (h0)']
    s = _section(('feat(p): reshape (round 2)', 'BREAKING CHANGE: x'), 'feat(p): reshape')
    assert _lines(s) == ['- **p:** BREAKING: reshape (h0)']
    assert _lines(_section('feat(p): reshape', 'feat(p)!: reshape')) == ['- **p:** BREAKING: reshape (h0)']


def test_release_commits_are_still_skipped_when_collapsing():
    assert 'No changes recorded.' in _section('chore(release): v0.0.1')


def test_the_releasing_guide_names_the_flow():
    text = ' '.join((REAL / 'docs' / 'RELEASING.md').read_text(encoding='utf-8').split())
    for needle in ('git tag -s', '--draft', 'tools/release/', 'actions/upload-artifact', 'actions/setup-node',
                   'three-OS', 'delete the draft', 'release-bump', 'spec_version', 'chore(release): vX.Y.Z'):
        assert needle in text, needle
