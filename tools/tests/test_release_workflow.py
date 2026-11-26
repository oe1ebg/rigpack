"""The staged release workflow tools/release/release.yml (SPEC R16, R17, ADR 0029)."""
import importlib.util
import pathlib
import re

import pytest
import yaml

REAL = pathlib.Path(__file__).resolve().parents[2]
STAGED = REAL / 'tools' / 'release' / 'release.yml'
SPEC = importlib.util.spec_from_file_location('release', REAL / 'tools' / 'release.py')
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)

ALLOWED = {
    'actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1',
    'astral-sh/setup-uv@68559e99cc807c1eb7e9238fd43a15bba460eec2 # v10.3.3',
    'actions/setup-node@949feb2413d6458794dcd2491c4babbbce0c15c1 # v7.1.0',
    'actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2',
}
FIFTH = 'actions/cache@0000000000000000000000000000000000000000 # v1.0.0'


def problems(text):
    """What is wrong with a workflow text, one string per problem (empty list: it passes)."""
    out = []
    try:
        doc = yaml.safe_load(text)
    except yaml.YAMLError as e:
        return ['does not parse: %s' % e]
    triggers = doc.get(True, doc.get('on'))  # YAML 1.1 reads the key `on` as True
    if triggers != {'push': {'tags': ['v*']}}:
        out.append('trigger is not a tag push only')
    if doc.get('permissions') != {'contents': 'read'}:
        out.append('top-level permissions are not contents: read')
    if sorted(doc['jobs']) != ['check', 'release', 'testkit']:
        out.append('jobs are not check, testkit and release')
    writers = [name for name, job in doc['jobs'].items() if (job.get('permissions') or {}).get('contents') == 'write']
    if writers != ['release'] or len(re.findall(r'contents[:]\s*write', text)) != 1:
        out.append('contents: write is not exactly once in release')
    if 'packages: write' in text or re.search(r'packages[:]\s*write', text):
        out.append('packages: write')
    if 'secrets.' in text:
        out.append('secrets reference')
    for token in re.findall(r'\$\{\{\s*([^}]*?)\s*\}\}', text):
        if 'token' in token.lower() and token != 'github.token':
            out.append('token other than github.token: %s' % token)
    commands = set(release.commands())
    for cmd in re.findall(r'release\.py\s+(?:--\S+\s+\S+\s+)*([\w-]+)', text):
        if cmd not in commands:
            out.append('unknown release.py command: %s' % cmd)
    uses = re.findall(r'^\s*-?\s*uses[:]\s*(.+?)\s*$', text, re.M)
    for u in uses:
        if u not in ALLOWED:
            out.append('unexpected action: %s' % u)
    if 'actions/cache' in text or 'download-artifact' in text:
        out.append('cache or download-artifact')
    for job in doc['jobs'].values():
        for step in job['steps']:
            if str(step.get('uses', '')).startswith('actions/checkout') and \
                    (step.get('with') or {}).get('persist-credentials') is not False:
                out.append('checkout keeps credentials')
            if str(step.get('uses', '')).startswith('astral-sh/setup-uv') and \
                    (step.get('with') or {}).get('enable-cache') is not False:
                out.append('setup-uv caches')
    rel = [s for s in doc['jobs']['release']['steps'] if 'gh release create' in s.get('run', '')]
    if len(rel) != 1 or '--draft' not in rel[0]['run'] or '--verify-tag' not in rel[0]['run']:
        out.append('gh release create without --draft and --verify-tag')
    elif 'dist/' in rel[0]['run'] or 'testkit' in rel[0]['run']:
        out.append('the test product is attached')
    return out


@pytest.fixture
def text():
    return STAGED.read_text(encoding='utf-8')


def test_the_staged_workflow_passes(text):
    assert problems(text) == []


def test_the_commands_come_from_the_tool_itself(text):
    used = set(re.findall(r'release\.py\s+([\w-]+)', text))
    assert used == {'check', 'source-archive', 'checksums', 'notes'}
    assert used <= set(release.commands())


def test_the_jobs_and_the_proof_build(text):
    doc = yaml.safe_load(text)
    assert doc['jobs']['testkit']['needs'] == 'check'
    assert sorted(doc['jobs']['release']['needs']) == ['check', 'testkit']
    for needle in ('node-version: "26"', 'package-manager-cache: false', 'pnpm install --frozen-lockfile', 'maturin build',
                   '3.9 3.12', 'cargo build --release --locked', 'if-no-files-found: error'):
        assert needle in text, needle
    assert 'fake-radios' not in text
    assert text.count('actions/upload-artifact@') == 3


@pytest.mark.parametrize('mutate, expected', [
    (lambda t: t.replace('    tags: ["v*"]', '    tags: ["v*"]\n  workflow_dispatch:'), 'trigger'),
    (lambda t: t.replace('    timeout-minutes: 10\n', '    timeout-minutes: 10\n    permissions' ':\n      contents: write\n', 1),
     'contents: write'),
    (lambda t: t.replace('      contents: write', '      contents: write\n      packages: write'), 'packages: write'),
    (lambda t: t.replace('${{ github.token }}', '${{ secrets.EXTRA }}'), 'secrets'),
    (lambda t: t.replace('release.py notes', 'release.py publish'), 'unknown release.py command'),
    (lambda t: t.replace('  release' ':\n', '  release' ':\n    # x\n', 1).replace(
        '      - run: uv run tools/release.py check "${GITHUB_REF_NAME}"',
        '      - uses: %s\n      - run: uv run tools/release.py check "${GITHUB_REF_NAME}"' % FIFTH), 'unexpected action'),
    (lambda t: t.replace('--draft ', ''), '--draft'),
    (lambda t: t.replace('persist-credentials: false', 'persist-credentials: true', 1), 'credentials'),
    (lambda t: t.replace('permissions' ':\n  contents: read', 'permissions' ':\n  contents: write', 1), 'top-level'),
])
def test_each_assertion_fails_on_a_mutated_copy(tmp_path, text, mutate, expected):
    copy = tmp_path / 'release.yml'
    copy.write_text(mutate(text), encoding='utf-8')
    found = problems(copy.read_text(encoding='utf-8'))
    assert found, expected
    assert any(expected in f for f in found), (expected, found)


def test_the_mutations_really_change_the_text(text):
    assert '    tags: ["v*"]' in text and '      contents: write' in text and '--draft ' in text
