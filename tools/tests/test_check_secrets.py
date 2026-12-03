"""Unit tier: tools/check_secrets.py against a fake `betterleaks` on PATH, in temporary git repositories, synthetic data only."""
import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import sys

import pytest

try:
    import tomllib
except ImportError:  # Python 3.10
    tomllib = None

TOOLS = pathlib.Path(__file__).resolve().parents[1]
GIT = shutil.which('git')
pytestmark = pytest.mark.skipif(GIT is None, reason='needs git')

SPEC = importlib.util.spec_from_file_location('check_secrets', TOOLS / 'check_secrets.py')
cs = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cs)

FAKE = """#!{python}
import json, os, pathlib, sys
d = pathlib.Path(os.environ['FAKE_DIR'])
rec = {'argv': sys.argv[1:], 'stdin': sys.stdin.read() if not sys.stdin.isatty() else '',
        'toml': os.environ.get('BETTERLEAKS_CONFIG_TOML'),
        'env': {k: os.environ.get(k) for k in ('BETTERLEAKS_CONFIG', 'GITLEAKS_CONFIG', 'GITLEAKS_CONFIG_TOML', 'RIGPACK_DENY_LIST')}}
KNOWN = {'dir': {'--redact=100', '--no-banner', '--no-color', '-f', '-r', '--max-decode-depth=2'},
         'git': {'--redact=100', '--no-banner', '--no-color', '-f', '-r', '--staged', '--log-opts=--all', '--max-decode-depth=2'}}
if sys.argv[1] not in KNOWN:
    sys.exit(126)
_args = sys.argv[2:]
_skip = {0} if sys.argv[1] in ('dir', 'git') else set()
_vals = {_args.index('-f') + 1, _args.index('-r') + 1} if '-f' in _args and '-r' in _args else set()
for _i, _a in enumerate(_args):
    if _i in _skip or _i in _vals:
        continue
    if _a.startswith('-') and _a not in KNOWN[sys.argv[1]]:
        sys.exit(126)
if len(sys.argv) > 2 and sys.argv[1] == 'dir':
    root = pathlib.Path(sys.argv[2])
    rec['files'] = sorted(str(p.relative_to(root)).replace(os.sep, '/') for p in root.rglob('*') if p.is_file())
    rec['tree'] = str(root)
rep = sys.argv[sys.argv.index('-r') + 1]
rec['report'] = rep
(d / 'rec.json').write_text(json.dumps(rec), encoding='utf-8')
with (d / 'runs.jsonl').open('a', encoding='utf-8') as _log:
    _log.write(json.dumps({'toml': rec['toml'], 'report_existed': pathlib.Path(rep).exists()}) + '\\n')
_toml = rec['toml'] or ''
_fail = None
if os.environ.get('FAKE_BROKEN_MARKER') and os.environ['FAKE_BROKEN_MARKER'] in _toml.split('[[rules]]')[0]:
    _fail = 'unable to load config from env var error="toml: broken"'
elif os.environ.get('FAKE_FATAL_ID'):
    _fail = 'unable to load config from env var error="%s: invalid regex"' % os.environ['FAKE_FATAL_ID']
elif os.environ.get('FAKE_INVALID_MARKER'):
    for _blk in _toml.split('[[rules]]')[1:]:
        _m = __import__('re').search(r'id = "(deny-\\d+)"', _blk)
        if _m and os.environ['FAKE_INVALID_MARKER'] in _blk:
            _fail = 'unable to load config from env var error="%s: invalid regex ... useDefault"' % _m.group(1)
            break
if _fail:
    sys.stderr.write('\\x1b[31mFTL\\x1b[0m ' + _fail + ' config=' + json.dumps(_toml) + '\\n')
    sys.exit(1)
if not os.environ.get('FAKE_NOREPORT'):
    pathlib.Path(rep).write_text(os.environ.get('FAKE_REPORT', '[]').replace('@TREE@', json.dumps(rec.get('tree', ''))[1:-1]), encoding='utf-8')
sys.exit(int(os.environ.get('FAKE_RC', '0')))
"""


@pytest.fixture
def env(tmp_path, monkeypatch):
    bin_dir = tmp_path / 'bin'
    bin_dir.mkdir()
    fake = bin_dir / 'betterleaks'
    fake.write_text(FAKE.replace('{python}', sys.executable), encoding='utf-8')
    fake.chmod(0o755)
    if os.name == 'nt':
        (bin_dir / 'betterleaks.cmd').write_text('@"%s" "%s" %%*\n' % (sys.executable, fake), encoding='utf-8')
    work = tmp_path / 'fake'
    work.mkdir()
    for k in ('RIGPACK_DENY_LIST', 'BETTERLEAKS_CONFIG', 'GITLEAKS_CONFIG', 'GITLEAKS_CONFIG_TOML', 'FAKE_REPORT', 'FAKE_RC', 'FAKE_NOREPORT',
              'FAKE_INVALID_MARKER', 'FAKE_BROKEN_MARKER', 'FAKE_FATAL_ID'):
        monkeypatch.delenv(k, raising=False)
    monkeypatch.setenv('PATH', str(bin_dir) + os.pathsep + os.environ.get('PATH', ''))
    monkeypatch.setenv('FAKE_DIR', str(work))
    return work


@pytest.fixture
def repo(tmp_path, monkeypatch):
    r = tmp_path / 'repo'
    r.mkdir()
    for args in (['init', '-q'], ['config', 'user.email', 'a@example.invalid'], ['config', 'user.name', 'a']):
        subprocess.run([GIT, *args], cwd=r, check=True, capture_output=True)
    (r / '.betterleaks.toml').write_text('[extend]\nuseDefault = true\n', encoding='utf-8')
    (r / 'a.txt').write_text('tracked\n', encoding='utf-8')
    (r / 'sub').mkdir()
    (r / 'sub' / 'b.txt').write_text('tracked too\n', encoding='utf-8')
    (r / '.gitignore').write_text('ignored.txt\n', encoding='utf-8')
    subprocess.run([GIT, 'add', '.'], cwd=r, check=True, capture_output=True)
    subprocess.run([GIT, '-c', 'commit.gpgsign=false', 'commit', '-qm', 'x'], cwd=r, check=True, capture_output=True)
    (r / 'untracked.txt').write_text('u\n', encoding='utf-8')
    (r / 'ignored.txt').write_text('i\n', encoding='utf-8')
    monkeypatch.chdir(r)
    return r


def rec(env):
    return json.loads((env / 'rec.json').read_text(encoding='utf-8'))


def run(capsys, *argv):
    code = cs.main(list(argv))
    out = capsys.readouterr()
    return code, out.out, out.err


def test_tree_mode_copies_only_tracked_files_and_cleans_up(env, repo, capsys):
    code, out, _ = run(capsys)
    r = rec(env)
    assert code == 0 and '0 finding(s)' in out
    assert r['argv'][0] == 'dir'
    assert r['files'] == ['.betterleaks.toml', '.gitignore', 'a.txt', 'sub/b.txt']
    assert not pathlib.Path(r['tree']).exists() and not pathlib.Path(r['report']).exists()
    assert not pathlib.Path(r['report']).parent.exists()


def test_every_run_passes_the_fixed_options_and_never_a_config_or_verbose_flag(env, repo, capsys):
    for mode in ('--tree', '--staged', '--history'):
        (env / 'rec.json').unlink(missing_ok=True)
        run(capsys, mode)
        a = rec(env)['argv']
        for f in ('--redact=100', '--no-banner', '--no-color', '-r'):
            assert f in a
        assert a[a.index('-f') + 1] == 'json'
        assert not {'--config', '-c', '--verbose', '-v', '--match-context'} & set(a)


def test_staged_mode_runs_git_staged_without_stdin(env, repo, capsys):
    (repo / 'new.txt').write_text('staged line\n', encoding='utf-8')
    subprocess.run([GIT, 'add', 'new.txt'], cwd=repo, check=True, capture_output=True)
    code, out, _ = run(capsys, '--staged')
    r = rec(env)
    assert code == 0 and '0 finding(s)' in out
    assert r['argv'][:3] == ['git', r['argv'][1], '--staged']
    assert pathlib.Path(r['argv'][1]).resolve() == repo.resolve()
    assert r['argv'][3:] == ['--redact=100', '--no-banner', '--no-color', '-f', 'json', '-r', r['report']]
    assert r['stdin'] == ''
    assert not pathlib.Path(r['report']).parent.exists()


def test_the_fake_rejects_unknown_flags_like_the_real_tool(env, tmp_path):
    fake = tmp_path / 'bin' / 'betterleaks'  # the Python fake itself, never the .cmd launcher
    for args in (['stdin', '--git-diff'], ['git', '.', '--git-diff'], ['dir', '.', '--bogus']):
        r = subprocess.run([sys.executable, fake, *args, '-r', str(tmp_path / 'r.json')], capture_output=True)
        assert r.returncode == 126
        assert not (tmp_path / 'r.json').exists()


def test_staged_findings_are_listed_without_values(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('FAKE_REPORT', json.dumps([{'RuleID': 'r1', 'File': 'new.txt', 'StartLine': 3, 'Secret': 'zzSECRETzz',
                                                   'Match': 'zzm', 'Line': 'zzl'}]))
    monkeypatch.setenv('FAKE_RC', '1')
    code, out, err = run(capsys, '--staged')
    assert code == 1 and 'r1 new.txt:3' in out and '1 finding(s)' in out
    for text in (out, err):
        assert 'zzSECRETzz' not in text and 'zzm' not in text and 'zzl' not in text


def test_history_mode_scans_every_ref(env, repo, capsys):
    run(capsys, '--history')
    a = rec(env)['argv']
    assert a[0] == 'git' and '--log-opts=--all' in a
    assert pathlib.Path(a[1]).resolve() == repo.resolve()


@pytest.mark.parametrize('flag', [
    '--validation', '--validation-timeout', '--diagnostics', '--diagnostics-dir', '--unsafe-auto-load-config', '--config',
    '-c', '--baseline-path', '-b', '--ignore-gitleaks-allow', '--verbose', '-v', '--match-context', '--report-template',
    '--experiments', '--redact', '-f', '--report-format', '-r', '--report-path', '--trust-local-git-config', '--pre-commit'])
def test_refused_flags_exit_2_without_starting_betterleaks(env, repo, capsys, flag):
    for extra in ([flag], [flag + '=x'], [flag, 'x']):
        code, out, err = run(capsys, *extra)
        assert code == 2
        assert not (env / 'rec.json').exists()


def test_the_refusal_names_the_flag_and_nothing_of_the_value(env, repo, capsys):
    code, out, err = run(capsys, '--config=zzsecretvalue')
    assert code == 2 and '--config' in err and 'zzsecretvalue' not in out + err


@pytest.mark.parametrize('sub', ['stdin', 'validate', 'github', 'gitlab', 'huggingface', 's3'])
def test_other_subcommands_are_refused(env, repo, capsys, sub):
    code, _, err = run(capsys, sub)
    assert code == 2 and sub in err and not (env / 'rec.json').exists()


def test_a_harmless_extra_argument_is_passed_through(env, repo, capsys):
    code, _, _ = run(capsys, '--max-decode-depth=2')
    assert code == 0 and '--max-decode-depth=2' in rec(env)['argv']


def parse(text):
    if tomllib is None:
        pytest.skip('no tomllib')
    return tomllib.loads(text)


def test_the_config_is_tracked_config_plus_one_rule_per_pattern(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zz"q\\w+|plain/slash\n\n  ')
    monkeypatch.setenv('BETTERLEAKS_CONFIG', 'x')
    monkeypatch.setenv('GITLEAKS_CONFIG', 'x')
    monkeypatch.setenv('GITLEAKS_CONFIG_TOML', 'x')
    code, out, err = run(capsys)
    r = rec(env)
    assert code == 0
    assert r['env'] == {'BETTERLEAKS_CONFIG': None, 'GITLEAKS_CONFIG': None, 'GITLEAKS_CONFIG_TOML': None,
                        'RIGPACK_DENY_LIST': None}
    assert 'useDefault = true' in r['toml']
    cfg = parse(r['toml'])
    rules = cfg['rules']
    assert [x['id'] for x in rules] == ['deny-1', 'deny-2']
    assert rules[0]['regex'] == '(?i)zz"q\\w+'
    assert rules[1]['regex'] == '(?i)plain/slash'  # a slash does not split a pattern
    assert cfg['extend']['useDefault'] is True
    for x in rules:
        assert 'zz' not in x['description'] and 'plain' not in x['description']
    for text in (out, err):
        assert 'zz' not in text and 'plain' not in text and 'regex' not in text
    assert 'skipped' not in out


def test_the_config_is_never_written_to_a_file(env, repo, capsys, monkeypatch, tmp_path):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzpattern')
    run(capsys)
    for p in list(tmp_path.rglob('*')) + list(repo.rglob('*')):
        if p.is_file() and '.git' not in p.parts and env not in p.parents:
            assert 'zzpattern' not in p.read_text(encoding='utf-8', errors='replace'), p


def test_without_a_deny_list_the_tracked_rules_run_alone(env, repo, capsys):
    code, out, _ = run(capsys)
    assert code == 0 and 'deny rules skipped' in out
    assert 'deny-1' not in rec(env)['toml'] and 'useDefault = true' in rec(env)['toml']


def test_findings_are_listed_without_values(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzpattern')
    findings = [{'RuleID': 'deny-1', 'File': '@TREE@/sub/b.txt', 'StartLine': 7, 'Commit': '', 'Secret': 'zzSECRETzz',
                 'Match': 'zzpattern here', 'Line': 'the line zzpattern text'},
                {'RuleID': 'generic-api-key', 'File': 'a.txt', 'StartLine': 1, 'Secret': 'zzSECRETzz'}]
    monkeypatch.setenv('FAKE_REPORT', json.dumps(findings))
    monkeypatch.setenv('FAKE_RC', '1')
    code, out, err = run(capsys)
    assert code == 1
    assert 'deny-1 sub/b.txt:7' in out and 'generic-api-key a.txt:1' in out and '2 finding(s)' in out
    for text in (out, err):
        assert 'zzSECRETzz' not in text and 'zzpattern' not in text and 'the line' not in text


def test_relative_maps_reported_paths_to_posix_repository_paths(tmp_path):
    tree = tmp_path / 'tree'
    (tree / 'sub').mkdir(parents=True)
    t = str(tree)
    assert cs.relative(t + '/sub/b.txt', tree) == 'sub/b.txt'
    assert cs.relative(t.replace('/', '\\') + '\\sub\\b.txt', tree) == 'sub/b.txt'
    assert cs.relative('sub\\b.txt', None) == 'sub/b.txt'
    assert cs.relative('new.txt', tree) == 'new.txt'
    assert cs.relative(t + '/gone/none.txt', tree) == 'gone/none.txt'
    link = tmp_path / 'link'
    try:
        link.symlink_to(tree, target_is_directory=True)
    except (OSError, NotImplementedError):
        return
    real = tree.resolve()
    assert cs.relative(str(real) + '/sub/b.txt', link) == 'sub/b.txt'
    assert cs.relative(str(link) + '/sub/b.txt', link) == 'sub/b.txt'
    assert cs.relative(str(link) + '/sub/b.txt', real) == 'sub/b.txt'


def test_an_empty_report_array_is_clean(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('FAKE_REPORT', '[]')
    code, out, _ = run(capsys)
    assert code == 0 and '0 finding(s)' in out


def test_tool_errors_exit_2_without_leaking(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzpattern')
    monkeypatch.setenv('FAKE_RC', '3')
    for setup in ('rc3', 'badjson', 'nofile', 'notfound'):
        if setup == 'badjson':
            monkeypatch.setenv('FAKE_RC', '0')
            monkeypatch.setenv('FAKE_REPORT', '{not json zzpattern')
        if setup == 'nofile':
            monkeypatch.setenv('FAKE_NOREPORT', '1')
        if setup == 'notfound':
            monkeypatch.setenv('PATH', os.defpath if os.name != 'nt' else os.environ.get('SystemRoot', ''))
        code, out, err = run(capsys)
        assert code == 2, setup
        for text in (out, err):
            assert 'zzpattern' not in text and 'regex' not in text and 'useDefault' not in text


def test_the_pattern_split_matches_the_deny_list_check(monkeypatch):
    spec = importlib.util.spec_from_file_location('check_deny_list', TOOLS / 'check_deny_list.py')
    dl = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(dl)
    raw = 'a/b|c\n d \n||e\\d|f'
    monkeypatch.setenv('RIGPACK_DENY_LIST', raw)
    assert cs.deny_patterns() == [p.pattern for p in dl.patterns()] == ['a/b', 'c', 'd', 'e\\d', 'f']


def test_toml_string_escapes_control_characters():
    s = cs.toml_string('a"\\\x01\x7f\té')
    assert s == '"a\\"\\\\\\u0001\\u007F\\té"'
    if tomllib:
        assert tomllib.loads('x = %s' % s)['x'] == 'a"\\\x01\x7f\té'


def test_the_tracked_config_extends_the_default_rules_and_has_no_deny_pattern():
    text = (TOOLS.parent / '.betterleaks.toml').read_text(encoding='utf-8')
    cfg = parse(text)
    assert cfg['extend']['useDefault'] is True
    assert text.lstrip().startswith('#') or text.lstrip().startswith('[extend]')
    lines = text.splitlines()
    for i, line in enumerate(lines):
        if line.strip().startswith('[allowlist') or line.strip().startswith('[[allowlists'):
            assert lines[i - 1].lstrip().startswith('#') or '#' in line  # an allowlist entry explains itself
    assert 'allowlist' not in cfg  # none until a test proves a false positive in a synthetic file


def test_no_staged_diff_output_leaks_into_the_report_dir(env, repo, capsys):
    run(capsys, '--staged')
    assert not pathlib.Path(rec(env)['report']).parent.exists()


def test_missing_config_and_non_repo(env, tmp_path, monkeypatch, capsys):
    plain = tmp_path / 'plain'
    plain.mkdir()
    monkeypatch.chdir(plain)
    code, _, err = run(capsys)
    assert code == 2 and 'git repository' in err


def runs(env):
    return [json.loads(x) for x in (env / 'runs.jsonl').read_text(encoding='utf-8').splitlines()]


def rule_ids(toml):
    return [b.split('id = "', 1)[1].split('"', 1)[0] for b in toml.split('[[rules]]')[1:]]


SKIP = 'secret scan: deny rule %d skipped (betterleaks cannot compile it; tools/check_deny_list.py still enforces it)'


def no_leak(out, err, allowed_skips=()):
    for text in (out, err):
        for bad in ('QQMARK', 'invalid regex', 'unable to load', 'useDefault', 'broken'):
            assert bad not in text
    for line in (out + err).splitlines():
        if 'deny-' in line:
            assert line.split()[0].startswith('deny-') and ':' in line.split()[1]


def test_one_invalid_pattern_is_skipped_and_the_scan_reruns(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzone\n(?=QQMARK)zz\nzzthree')
    monkeypatch.setenv('FAKE_INVALID_MARKER', 'QQMARK')
    monkeypatch.setenv('FAKE_REPORT', json.dumps([{'RuleID': 'deny-1', 'File': 'a.txt', 'StartLine': 1},
                                                  {'RuleID': 'deny-3', 'File': 'sub/b.txt', 'StartLine': 2}]))
    monkeypatch.setenv('FAKE_RC', '1')
    code, out, err = run(capsys)
    rs = runs(env)
    assert code == 1 and len(rs) == 2
    assert rule_ids(rs[0]['toml']) == ['deny-1', 'deny-2', 'deny-3']
    assert rule_ids(rs[1]['toml']) == ['deny-1', 'deny-3']
    assert not rs[1]['report_existed']
    assert out.splitlines() == [SKIP % 2, 'deny-1 a.txt:1', 'deny-3 sub/b.txt:2', 'secret scan: 2 finding(s)']
    assert err == ''
    no_leak(out, err)


def test_two_invalid_patterns_are_skipped_in_turn(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'QQMARK1\nzztwo\nQQMARK3\nzzfour')
    monkeypatch.setenv('FAKE_INVALID_MARKER', 'QQMARK')
    code, out, err = run(capsys)
    rs = runs(env)
    assert code == 0 and len(rs) == 3
    assert rule_ids(rs[2]['toml']) == ['deny-2', 'deny-4']
    assert out.splitlines() == [SKIP % 1, SKIP % 3, 'secret scan: 0 finding(s)']
    no_leak(out, err)


def test_only_the_named_rule_is_skipped_despite_the_escaped_config(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zza\nzzb\nQQMARK\nzzd')
    monkeypatch.setenv('FAKE_INVALID_MARKER', 'QQMARK')
    code, out, err = run(capsys)
    assert code == 0
    assert rule_ids(runs(env)[-1]['toml']) == ['deny-1', 'deny-2', 'deny-4']
    assert out.count('skipped') == 1 and SKIP % 3 in out
    no_leak(out, err)


def test_valid_patterns_run_once_with_unchanged_output(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzone|zztwo')
    monkeypatch.setenv('FAKE_INVALID_MARKER', 'QQMARK')
    code, out, err = run(capsys)
    assert code == 0 and len(runs(env)) == 1
    assert out == 'secret scan: 0 finding(s)\n' and err == ''


def test_an_empty_deny_list_runs_once_with_the_existing_note(env, repo, capsys):
    code, out, err = run(capsys)
    assert len(runs(env)) == 1
    assert out == 'secret scan: deny rules skipped (RIGPACK_DENY_LIST is empty or not set)\nsecret scan: 0 finding(s)\n'


def test_a_broken_tracked_config_ends_with_the_config_message(env, repo, capsys, monkeypatch):
    (repo / '.betterleaks.toml').write_text('[extend]\nuseDefault = true\n# QQMARK\n', encoding='utf-8')
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzone\nzztwo')
    monkeypatch.setenv('FAKE_BROKEN_MARKER', 'QQMARK')
    code, out, err = run(capsys)
    assert code == 2 and err == 'secret scan: betterleaks could not load its config\n' and out == ''
    assert len(runs(env)) == 1
    no_leak(out, err)


@pytest.mark.parametrize('fatal', ['other-rule', 'deny-9'])
def test_an_invalid_rule_that_is_not_an_active_deny_rule_is_a_config_failure(env, repo, capsys, monkeypatch, fatal):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzone\nzztwo')
    monkeypatch.setenv('FAKE_FATAL_ID', fatal)
    code, out, err = run(capsys)
    assert code == 2 and err == 'secret scan: betterleaks could not load its config\n'
    assert 'skipped' not in out and len(runs(env)) == 1
    no_leak(out, err)


def test_a_rule_reported_again_after_it_was_dropped_does_not_loop(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'zzone\nzztwo\nzzthree')
    monkeypatch.setenv('FAKE_FATAL_ID', 'deny-2')
    code, out, err = run(capsys)
    assert code == 2 and 'could not load its config' in err
    assert out.count('skipped') == 1 and len(runs(env)) == 2


def test_the_run_count_is_bounded_by_the_pattern_count_plus_one(env, repo, capsys, monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'QQMARK1\nQQMARK2\nQQMARK3')
    monkeypatch.setenv('FAKE_INVALID_MARKER', 'QQMARK')
    monkeypatch.setenv('FAKE_NOREPORT', '1')
    code, out, err = run(capsys)
    assert len(runs(env)) <= 4 and out.count('skipped') == 3
    assert code == 2


def test_the_ansi_codes_around_the_fatal_line_are_ignored():
    text = '\x1b[31mFTL\x1b[0m error="deny-\x1b[1m7: invalid regex" {"deny-2": 1}'
    assert cs.load_failure(text) == (True, 7)
    assert cs.load_failure('\x1b[31mFTL\x1b[0m error="deny-7:\x1b[0m invalid regex" deny-2') == (True, 7)
    assert cs.load_failure('ordinary output deny-2') == (False, None)
