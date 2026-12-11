"""Unit tier for tools/check_schema_freeze.py (data-free: the checks run on temporary copies of the kit schemas and of the
frozen record, which the tests then damage; the repository's own schemas and record are never written)."""
import copy
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_schema_freeze as cf  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
GIT = shutil.which('git')
needs_git = pytest.mark.skipif(GIT is None, reason='needs git')
SCHEMA = 'document.schema.json'


def load(path):
    return json.loads(path.read_text(encoding='utf-8'))


def save(path, doc):
    path.write_text(json.dumps(doc, indent=2) + '\n', encoding='utf-8')


def git(root, *args):
    subprocess.run([GIT, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', '-c', 'commit.gpgsign=false',
                    '-C', str(root), *args], check=True, capture_output=True, text=True, encoding='utf-8')


@pytest.fixture()
def tree(tmp_path):
    """A copy of the schemas and the frozen record, no git."""
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    return tmp_path


@pytest.fixture()
def repo(tree):
    """The same tree as a git repository with the schemas and record committed and origin/main at that commit."""
    git(tree, 'init', '-q')
    git(tree, 'add', '-A')
    git(tree, 'commit', '-q', '-m', 'base')
    git(tree, 'update-ref', 'refs/remotes/origin/main', 'HEAD')
    return tree


def record_path(root):
    return root / 'spec' / 'schema' / 'frozen.json'


def approval(schema=SCHEMA, **over):
    line = {'owner': 'the owner', 'date': '2026-12-10', 'schema': schema, 'change': 'a test change'}
    line.update(over)
    return line


def rewrite_schema(root, name=SCHEMA, bump=None, record=False):
    """Change the text of one schema (and optionally its version and its record entry)."""
    path = root / 'spec' / 'schema' / name
    doc = load(path)
    doc['description'] = doc.get('description', '') + ' changed'
    if bump:
        doc['x-schema-version'] = bump
    path.write_text(json.dumps(doc, indent=2) + '\n', encoding='utf-8')
    if record:
        rec = load(record_path(root))
        rec['schemas'][name] = {'version': doc['x-schema-version'], 'sha256': hashlib.sha256(path.read_bytes()).hexdigest()}
        save(record_path(root), rec)


def problems_of(root, base=None):
    problems, _ = cf.check(root, base)
    return problems


def named(problems, text):
    return [p for p in problems if text in p]


# ------------------------------------------------------------------------------------------------ the entries

def test_the_repository_as_it_is_has_no_entry_problem():
    problems = []
    cf.check_entries(ROOT, json.loads((ROOT / cf.RECORD).read_text(encoding='utf-8')), problems)
    assert problems == []


def test_a_changed_schema_without_a_version_bump_fails_and_names_it(tree):
    rewrite_schema(tree)
    problems = problems_of(tree, 'HEAD')
    assert named(problems, SCHEMA + ': the schema differs')


def test_a_changed_schema_with_a_bump_but_no_record_update_fails(tree):
    rewrite_schema(tree, bump='1.0.1')
    problems = problems_of(tree, 'HEAD')
    assert named(problems, SCHEMA + ': x-schema-version is 1.0.1')
    assert named(problems, 'frozen record entry is not updated')


def test_a_record_version_that_differs_fails_even_when_the_digest_matches(tree):
    rec = load(record_path(tree))
    rec['schemas'][SCHEMA]['version'] = '1.0.1'
    save(record_path(tree), rec)
    assert named(problems_of(tree, 'HEAD'), SCHEMA + ': x-schema-version is 1.0.0, the frozen record says 1.0.1')


def test_a_new_schema_without_an_entry_fails_and_names_the_file(tree):
    shutil.copy(tree / 'spec' / 'schema' / SCHEMA, tree / 'spec' / 'schema' / 'extra.schema.json')
    assert named(problems_of(tree, 'HEAD'), 'extra.schema.json: has no entry')


def test_an_entry_without_a_schema_fails_and_names_the_entry(tree):
    (tree / 'spec' / 'schema' / SCHEMA).unlink()
    assert named(problems_of(tree, 'HEAD'), SCHEMA + ', which does not exist')


def test_a_malformed_entry_fails(tree):
    rec = load(record_path(tree))
    rec['schemas'][SCHEMA] = {'version': 1}
    save(record_path(tree), rec)
    assert named(problems_of(tree, 'HEAD'), 'needs a version and a sha256')


def test_a_schema_that_is_not_json_fails(tree):
    (tree / 'spec' / 'schema' / SCHEMA).write_text('[1]', encoding='utf-8')
    assert named(problems_of(tree, 'HEAD'), SCHEMA + ': not a JSON object')


def test_a_missing_record_fails_and_names_it(tree):
    record_path(tree).unlink()
    problems = problems_of(tree, 'HEAD')
    assert problems == ['the frozen record spec/schema/frozen.json is missing']


@pytest.mark.parametrize('text', ['{not json', '[]', '{"approvals": []}', '{"schemas": []}'])
def test_an_unusable_record_fails(tree, text):
    record_path(tree).write_text(text, encoding='utf-8')
    problems = problems_of(tree, 'HEAD')
    assert len(problems) == 1 and 'frozen record' in problems[0]


# ---------------------------------------------------------------------------------------- the approval lines

@pytest.mark.parametrize('line', [
    {'date': '2026-12-10', 'schema': SCHEMA, 'change': 'x'},
    approval(change=''),
    approval(owner='  '),
    {**approval(), 'extra': 1},
    approval(date='2026-13-01'),
    approval(date='10.12.2026'),
    approval(date='2026-02-30'),
    approval(date=20261210),
    approval(schema='pack.json'),
    approval(schema='../x.schema.json'),
    approval(schema=3),
    'text',
])
def test_a_malformed_approval_line_fails(tree, line):
    rec = load(record_path(tree))
    rec['approvals'] = [line]
    save(record_path(tree), rec)
    assert named(problems_of(tree, 'HEAD'), 'approval line 1')


def test_approvals_that_are_not_a_list_fail(tree):
    rec = load(record_path(tree))
    rec['approvals'] = {}
    save(record_path(tree), rec)
    assert named(problems_of(tree, 'HEAD'), 'approvals must be a list')


def test_a_well_formed_line_is_accepted(tree):
    problems = []
    assert cf.check_approvals({'approvals': [approval()]}, problems) == [approval()]
    assert problems == []


# ----------------------------------------------------------------------------------------- the base revision

@needs_git
def test_an_unapproved_entry_change_fails_with_an_explicit_base(repo):
    rewrite_schema(repo, bump='1.0.1', record=True)
    assert named(problems_of(repo, 'HEAD'), SCHEMA + ': the frozen record entry was changed')


@needs_git
def test_a_correct_approval_with_an_explicit_base_passes(repo):
    rewrite_schema(repo, bump='1.0.1', record=True)
    rec = load(record_path(repo))
    rec['approvals'].append(approval())
    save(record_path(repo), rec)
    assert problems_of(repo, 'HEAD') == []
    assert cf.main(['--root', str(repo), '--base', 'HEAD', '-q']) == 0


@needs_git
def test_a_line_that_the_base_already_has_does_not_approve_a_new_change(repo):
    rec = load(record_path(repo))
    rec['approvals'].append(approval())
    save(record_path(repo), rec)
    git(repo, 'commit', '-q', '-am', 'approval')
    rewrite_schema(repo, bump='1.0.1', record=True)
    assert named(problems_of(repo, 'HEAD'), 'has no new approval line')


@needs_git
def test_a_new_line_for_another_schema_does_not_approve_the_change(repo):
    rewrite_schema(repo, bump='1.0.1', record=True)
    rec = load(record_path(repo))
    rec['approvals'].append(approval('pack.schema.json'))
    save(record_path(repo), rec)
    assert named(problems_of(repo, 'HEAD'), SCHEMA + ': the frozen record entry was changed')


@needs_git
def test_a_malformed_new_line_never_counts_as_an_approval(repo):
    rewrite_schema(repo, bump='1.0.1', record=True)
    rec = load(record_path(repo))
    rec['approvals'].append(approval(date='2026-13-01'))
    save(record_path(repo), rec)
    problems = problems_of(repo, 'HEAD')
    assert named(problems, f"approval line {len(rec['approvals'])}") and named(problems, 'has no new approval line')


@needs_git
def test_an_added_and_a_removed_entry_need_their_own_lines(repo):
    shutil.copy(repo / 'spec' / 'schema' / SCHEMA, repo / 'spec' / 'schema' / 'extra.schema.json')
    rec = load(record_path(repo))
    rec['schemas']['extra.schema.json'] = copy.deepcopy(rec['schemas'][SCHEMA])
    del rec['schemas'][SCHEMA]
    (repo / 'spec' / 'schema' / SCHEMA).unlink()
    save(record_path(repo), rec)
    problems = problems_of(repo, 'HEAD')
    assert named(problems, 'extra.schema.json: the frozen record entry was added')
    assert named(problems, SCHEMA + ': the frozen record entry was removed')
    rec['approvals'] = [approval('extra.schema.json'), approval(SCHEMA)]
    save(record_path(repo), rec)
    assert problems_of(repo, 'HEAD') == []


@needs_git
def test_a_change_outside_the_entries_and_approvals_needs_no_line(repo):
    rec = load(record_path(repo))
    rec['comment'] = 'another comment'
    save(record_path(repo), rec)
    assert problems_of(repo, 'HEAD') == []


@needs_git
def test_the_default_base_is_the_merge_base_with_origin_main(repo):
    assert problems_of(repo) == []
    rewrite_schema(repo, bump='1.0.1', record=True)
    assert named(problems_of(repo), 'has no new approval line')


# ------------------------------------------------------------------------------- the base cannot be resolved

@pytest.mark.parametrize('ci', [None, 'true'])
def test_without_git_the_check_fails_whatever_the_environment(tree, monkeypatch, ci):
    if ci is None:
        monkeypatch.delenv('GITHUB_ACTIONS', raising=False)
    else:
        monkeypatch.setenv('GITHUB_ACTIONS', ci)
    monkeypatch.setenv('GIT_CEILING_DIRECTORIES', str(tree.parent))
    problems = problems_of(tree)
    assert named(problems, 'the base could not be resolved')


def test_a_missing_git_program_fails_the_same_way(tree, monkeypatch):
    monkeypatch.setenv('PATH', str(tree))
    assert named(problems_of(tree), 'the base could not be resolved')


@needs_git
def test_without_origin_main_the_check_fails(repo):
    git(repo, 'update-ref', '-d', 'refs/remotes/origin/main')
    done = subprocess.run([sys.executable, str(ROOT / 'tools' / 'check_schema_freeze.py'), '--root', str(repo)],
                          capture_output=True, text=True, encoding='utf-8')
    assert done.returncode == 1
    assert 'the base could not be resolved' in done.stdout


@needs_git
def test_a_shallow_history_fails(repo):
    sha = subprocess.run([GIT, '-C', str(repo), 'rev-parse', 'HEAD'], capture_output=True, text=True,
                         encoding='utf-8', check=True).stdout.strip()
    (repo / '.git' / 'shallow').write_text(sha + '\n', encoding='utf-8')
    assert named(problems_of(repo), 'history is shallow')


@needs_git
def test_a_base_that_is_no_revision_fails(repo):
    assert named(problems_of(repo, 'no-such-ref'), 'the base could not be resolved')


@needs_git
def test_a_base_without_a_record_file_fails_and_names_both(repo):
    git(repo, 'rm', '-q', '--cached', cf.RECORD)
    git(repo, 'commit', '-q', '-m', 'no record')
    problems = problems_of(repo, 'HEAD')
    assert named(problems, 'has no frozen record spec/schema/frozen.json')


@needs_git
def test_a_base_with_an_unusable_record_fails(repo):
    record_path(repo).write_text('{', encoding='utf-8')
    git(repo, 'commit', '-q', '-am', 'broken record')
    save(record_path(repo), json.loads((ROOT / cf.RECORD).read_text(encoding='utf-8')))
    assert named(problems_of(repo, 'HEAD'), 'at the base: not valid JSON')


def test_an_unresolvable_base_and_a_digest_mismatch_are_both_reported(tree, monkeypatch):
    monkeypatch.setenv('GIT_CEILING_DIRECTORIES', str(tree.parent))
    rewrite_schema(tree)
    problems = problems_of(tree)
    assert named(problems, 'the base could not be resolved') and named(problems, SCHEMA + ': the schema differs')


# --------------------------------------------------------------------------------------------- the command

def run_tool(root, *args):
    env = {k: v for k, v in os.environ.items() if k != 'PYTHONWARNINGS'}
    return subprocess.run([sys.executable, '-W', 'error::EncodingWarning', str(ROOT / 'tools' / 'check_schema_freeze.py'),
                           '--root', str(root), *args], capture_output=True, text=True, encoding='utf-8', env=env)


@needs_git
def test_several_problems_give_one_error_line_each_and_a_count(repo):
    rewrite_schema(repo)
    shutil.copy(repo / 'spec' / 'schema' / SCHEMA, repo / 'spec' / 'schema' / 'extra.schema.json')
    done = run_tool(repo, '--base', 'HEAD')
    lines = done.stdout.splitlines()
    assert done.returncode == 1
    errors = [line for line in lines if line.startswith('error: ')]
    assert len(errors) == 2 and lines[-1] == '2 problem(s)'


@needs_git
def test_a_clean_run_prints_nothing_with_q_and_ok_without(repo):
    done = run_tool(repo, '--base', 'HEAD', '-q')
    assert (done.returncode, done.stdout, done.stderr) == (0, '', '')
    done = run_tool(repo, '--base', 'HEAD')
    assert done.returncode == 0 and 'schema freeze check: ok' in done.stdout and done.stderr == ''
