"""The capability-matrix check (SPEC R19), with made-up need lists and a small made-up matrix."""
import ast
import pathlib
import subprocess
import sys

import pytest

TOOLS = pathlib.Path(__file__).resolve().parents[1]
ROOT = TOOLS.parent
sys.path.insert(0, str(TOOLS))
import check_capability_matrix as cm  # noqa: E402

TOOL = TOOLS / 'check_capability_matrix.py'
MATRIX = '''# Capability matrix

## Files and documents

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| F1 | made up | kit | R1 | K1 | a test | covered |
| F2 | made up | kit | R1 | 1.0 | a test | planned |

## Radio protocols

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| P1 | made up | kit | R1 | K2 | a test | covered |
| P2 | made up | pack | R1 | K2 | a test | pack |

## Notes

| P9 | outside the two tables | kit | R1 | K2 | a test | covered |
'''
ARGV_MARKER = 'argv-marker-7f3a'
STDERR_MARKER = 'stderr-marker-91bc'


@pytest.fixture
def matrix(tmp_path):
    path = tmp_path / 'matrix.md'
    path.write_text(MATRIX, encoding='utf-8')
    return path


def run(*args):
    done = subprocess.run([sys.executable, str(TOOL), *[str(a) for a in args]], capture_output=True, text=True,
                          encoding='utf-8', check=False)
    return done.returncode, done.stdout, done.stderr


def need_file(tmp_path, text):
    path = tmp_path / 'needs.txt'
    path.write_bytes(text if isinstance(text, bytes) else text.encode('utf-8'))
    return path


def printing(text, *, status=0):
    """A made-up command that prints `text`, writes a marker to stderr and ends with `status`."""
    code = ('import sys; sys.stdout.write(%r); sys.stderr.write(%r); sys.exit(%d)'
            % (text, STDERR_MARKER, status))
    return [sys.executable, '-c', code, ARGV_MARKER]


def test_all_covered_is_one_summary_line(matrix, tmp_path):
    needs = need_file(tmp_path, 'F1\n\tP1  \r\n')
    code, out, err = run('--name', 'x', '--matrix', matrix, '--needs-file', needs)
    assert (code, out, err) == (0, 'oracle x: 2 needed, 2 covered, 0 unknown, 0 not covered\n', '')


def test_command_gives_the_same_result_as_the_file(matrix, tmp_path):
    text = 'F1 F2 P7 P1\n'
    from_file = run('--matrix', matrix, '--needs-file', need_file(tmp_path, text))
    from_command = run('--matrix', matrix, '--needs-command', *printing(text))
    assert from_file[:2] == from_command[:2]
    assert from_command[2] == ''


def test_failures_in_the_order_of_first_appearance_and_duplicates_once(matrix, tmp_path):
    needs = need_file(tmp_path, 'P2 F1 P9 F2 P2 P9 F1')
    code, out, _ = run('--matrix', matrix, '--needs-file', needs)
    assert code == 1
    assert out.splitlines() == ['oracle unnamed: 4 needed, 1 covered, 1 unknown, 2 not covered',
                                'not-covered P2 (pack)', 'unknown P9', 'not-covered F2 (planned)']


def test_real_matrix(tmp_path):
    code, out, _ = run('--needs-file', need_file(tmp_path, 'F1 F2 P1 P2'))
    assert (code, out) == (0, 'oracle unnamed: 4 needed, 4 covered, 0 unknown, 0 not covered\n')


@pytest.mark.parametrize('args', [
    [],
    ['--name', ARGV_MARKER],
    ['--needs-file', ARGV_MARKER, '--needs-command', ARGV_MARKER],
    ['--needs-command'],
    ['--needs-file'],
    [ARGV_MARKER],
    ['--' + ARGV_MARKER, '--needs-file', 'n'],
    ['--needs-command=' + ARGV_MARKER],
    ['--needs-f', ARGV_MARKER],
])
def test_usage_errors_do_not_echo_arguments(args):
    code, out, err = run(*args)
    assert code == 2 and out == ''
    assert err.startswith('error: usage:') and len(err.splitlines()) == 1
    assert ARGV_MARKER not in err


@pytest.mark.parametrize('text, status, words', [
    ('F1', 0, None),
    ('F1', 3, 'command failed'),
    ('', 0, 'empty input'),
    (' \n\t ', 0, 'empty input'),
])
def test_command_outcomes_leak_nothing(matrix, text, status, words):
    code, out, err = run('--matrix', matrix, '--needs-command', *printing(text, status=status))
    assert ARGV_MARKER not in out + err and STDERR_MARKER not in out + err
    if words is None:
        assert code == 0 and err == ''
    else:
        assert code == 2 and out == '' and words in err and len(err.splitlines()) == 1


def test_command_that_cannot_start(matrix, tmp_path):
    code, out, err = run('--matrix', matrix, '--needs-command', tmp_path / ARGV_MARKER, ARGV_MARKER)
    assert (code, out, err) == (2, '', 'error: the command failed\n')


@pytest.mark.parametrize('token', ['word', 'f1', 'F1,', 'F', '12', '--', 'F1x', 'F١', 'Ä1'])
def test_bad_token_is_not_repeated(matrix, tmp_path, token):
    needs = need_file(tmp_path, 'F1 ' + token)
    code, out, err = run('--matrix', matrix, '--needs-file', needs)
    assert (code, out, err) == (2, '', 'error: bad token: the input holds a token that is not a row ID\n')


def test_input_that_is_not_utf8(matrix, tmp_path):
    expected = (2, '', 'error: input is not valid UTF-8\n')
    assert run('--matrix', matrix, '--needs-file', need_file(tmp_path, b'F1 \xff')) == expected
    code = "import sys; sys.stdout.buffer.write(bytes([255]))"
    assert run('--matrix', matrix, '--needs-command', sys.executable, '-c', code) == expected
    bad = tmp_path / 'bad.md'
    bad.write_bytes(b'\xff')
    assert run('--matrix', bad, '--needs-file', need_file(tmp_path, 'F1')) == expected


def test_missing_or_unusable_files(matrix, tmp_path):
    missing = tmp_path / ARGV_MARKER
    assert run('--matrix', matrix, '--needs-file', missing) == (2, '', 'error: the need file cannot be read\n')
    needs = need_file(tmp_path, 'F1')
    assert run('--matrix', missing, '--needs-file', needs) == (2, '', 'error: the matrix cannot be read\n')
    assert run('--matrix', tmp_path, '--needs-file', needs) == (2, '', 'error: the matrix cannot be read\n')
    empty = tmp_path / 'empty.md'
    empty.write_text('# nothing\n', encoding='utf-8')
    assert run('--matrix', empty, '--needs-file', needs) == (2, '', 'error: the matrix has no capability tables\n')


def test_main_in_process(matrix, tmp_path, capsys):
    assert cm.main(['--matrix', str(matrix), '--needs-file', str(need_file(tmp_path, 'P1'))]) == 0
    assert capsys.readouterr().out == 'oracle unnamed: 1 needed, 1 covered, 0 unknown, 0 not covered\n'


def test_only_the_standard_library_is_imported():
    tree = ast.parse(TOOL.read_text(encoding='utf-8'))
    names = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            names.update(alias.name.split('.')[0] for alias in node.names)
        elif isinstance(node, ast.ImportFrom):
            names.add(node.module.split('.')[0])
    assert names == {'argparse', 'pathlib', 're', 'subprocess', 'sys'}


def test_development_guide_shows_the_placeholder_policy_entry():
    text = (ROOT / 'docs' / 'DEVELOPMENT.md').read_text(encoding='utf-8')
    section = text.split('## The capability-matrix check', 1)[1].split('\n## ', 1)[0]
    assert ('["uv", "run", "python", "tools/check_capability_matrix.py", "--name", "a", "--needs-command", '
            '"{oracle_runner}"]') in section
    for word in ('.archon/.env', '.archon/radio-cps-factory.json', 'runner_env', 'CI never runs an oracle'):
        assert word in section, word


def test_spec_notes_record_the_decision():
    lines = (ROOT / 'SPEC.notes.md').read_text(encoding='utf-8').splitlines()
    assert any(line.startswith('2026-12-07') and 'capability-matrix check' in line for line in lines)
