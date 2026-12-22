"""Every test that a covered row of the capability matrix names exists (R11.12).

The matrix is docs/CAPABILITIES.md. The "Toy test" cell of a covered row names its tests between backticks. This check
reads each backticked token and tells a test name from the other things a cell names by one written rule:

A token is a test name when all of these hold:
  1. It is a lowercase identifier, or identifiers joined by `::` (a module path). The last segment is the name.
  2. The name has at least three words (two or more underscores).
  3. The name does not end in `_tests`: that is a module, as in `driver::live_set_tests`.
  4. The name is not a data name: a scenario, case, sequence kind or keyword that a JSON file of `conformance/`,
     `spec/` or `packs/` holds as a quoted string, or that names a file or folder there.

Everything else is not a test name and is not checked: crate names (`rigpack-io`), paths and file names (`edits/`,
`tests.rs`, `.tcb`), wildcards (`tag_*`), type names (`DriverPack::backup_state`), error codes (`read-not-declared`),
short module and keyword names (`rate`, `image_scaled`), and the data names of rule 4.

A test name exists when the repository has a Rust test function of that name, a Python test function of that name
(with or without the `test_` prefix), or a JS or TS test title that holds it. A row whose status is not `covered` is
not checked.
"""
import os
import pathlib
import re
import sys

TOOLS = pathlib.Path(__file__).resolve().parents[1]
ROOT = TOOLS.parent
sys.path.insert(0, str(TOOLS))
import check_capability_matrix as cm  # noqa: E402

SKIP_DIRS = {'node_modules', 'target', '.venv', '.git', 'dist', 'pkg', '.local', '__pycache__'}
IDENT_PATH = re.compile(r'[a-z][a-z0-9_]*(?:::[a-z][a-z0-9_]*)*')
DATA_DIRS = ('conformance', 'spec', 'packs')
JS_TITLE = re.compile(r'\b(?:it|test|describe)(?:\.\w+)*\(\s*([\'"`])((?:(?!\1).)*)\1', re.S)


def covered_rows(text):
    """The (row id, Toy test cell) pairs of the rows whose status is covered."""
    rows = []
    for section in cm.SECTIONS:
        rows += [(r[0], r[5]) for r in cm.table_rows(text, section) if r[-1] == 'covered']
    return rows


def names_of_tests(cell, data_names=frozenset()):
    """The backticked tokens of a cell that are test names by the rule above, as written."""
    names = []
    for token in re.findall(r'`([^`]+)`', cell):
        if not IDENT_PATH.fullmatch(token):
            continue
        last = token.split('::')[-1]
        if last.count('_') < 2 or last.endswith('_tests') or last in data_names:
            continue
        names.append(token)
    return names


def walk_files():
    for base, dirs, names in os.walk(ROOT):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        for name in names:
            yield pathlib.Path(base) / name


def repo_index():
    """(the names of the Rust and Python test functions, the JS and TS test titles, the data names)."""
    functions, titles, data = set(), [], set()
    for path in walk_files():
        rel = path.relative_to(ROOT).parts
        suffix = path.suffix
        if rel[0] in DATA_DIRS:
            data.update(re.split(r'[.]', part)[0] for part in rel)
        if suffix not in ('.rs', '.py', '.ts', '.js', '.json'):
            continue
        try:
            text = path.read_text(encoding='utf-8')
        except (UnicodeDecodeError, OSError):
            continue
        if suffix == '.rs':
            functions.update(re.findall(r'\bfn\s+(\w+)', text))
        elif suffix == '.py':
            functions.update(re.findall(r'\bdef\s+(\w+)', text))
        elif suffix in ('.ts', '.js'):
            titles += [m.group(2) for m in JS_TITLE.finditer(text)]
        elif rel[0] in DATA_DIRS:
            data.update(re.findall(r'"([a-z][a-z0-9_]*)"', text))
    return functions, titles, data


def exists(token, functions, titles):
    name = token.split('::')[-1]
    return name in functions or 'test_' + name in functions or any(name in t for t in titles)


def missing(text, functions, titles, data_names):
    """The (row id, token) pairs of covered rows that name a test that does not exist."""
    out = []
    for row, cell in covered_rows(text):
        out += [(row, t) for t in names_of_tests(cell, data_names) if not exists(t, functions, titles)]
    return out


# --- the matrix of the repository ------------------------------------------------------------------------------------

def test_every_test_that_a_covered_row_names_exists():
    functions, titles, data = repo_index()
    text = (ROOT / 'docs' / 'CAPABILITIES.md').read_text(encoding='utf-8')
    rows = covered_rows(text)
    assert len(rows) >= 50, len(rows)
    # the rule finds tests: a quiet extraction would pass anything
    assert sum(len(names_of_tests(cell, data)) for _, cell in rows) >= 100
    assert missing(text, functions, titles, data) == []


# --- a sample matrix --------------------------------------------------------------------------------------------------

SAMPLE = '''# Capability matrix

## Files and documents

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| F1 | made up | kit | R1 | K1 | `a_real_test_of_the_kit`, `rigpack-io` `tests.rs` `tag_*` `Format` | covered |
| F2 | made up | kit | R1 | K1 | `the_gone_test_of_the_kit`, `a_json_scenario_name` | covered |
| F3 | made up | kit | R1 | 1.0 | `a_planned_test_that_is_missing` | planned |
| F4 | made up | kit | R1 | K1 | `mod_tests::the_prefixed_python_test`, `driver::live_set_tests`, `ui_title_of_a_test` | covered |

## Radio protocols

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| P1 | made up | kit | R1 | K2 | `a_second_gone_test_name` | covered |
'''
SAMPLE_INDEX = ({'a_real_test_of_the_kit', 'test_the_prefixed_python_test'}, ['ui_title_of_a_test works'],
                {'a_json_scenario_name'})


def test_a_sample_matrix_names_its_missing_tests_by_row():
    functions, titles, data = SAMPLE_INDEX
    assert missing(SAMPLE, functions, titles, data) == [('F2', 'the_gone_test_of_the_kit'),
                                                         ('P1', 'a_second_gone_test_name')]


def test_a_row_that_is_not_covered_is_not_checked():
    functions, titles, data = SAMPLE_INDEX
    rows = dict(covered_rows(SAMPLE))
    assert 'F3' not in rows and set(rows) == {'F1', 'F2', 'F4', 'P1'}
    assert ('F3', 'a_planned_test_that_is_missing') not in missing(SAMPLE, functions, titles, data)


def test_the_rule_tells_a_test_name_from_the_other_tokens():
    cell = ('`rigpack-io` `tests::driver::a_long_test_name_here` `tests.rs` `tag_*` `DriverPack::backup_state` '
            '`image_scaled` `read-not-declared` `.tcb` `edits/` `a_scenario_name_here` `x::live_tests`')
    assert names_of_tests(cell, {'a_scenario_name_here'}) == ['tests::driver::a_long_test_name_here']
