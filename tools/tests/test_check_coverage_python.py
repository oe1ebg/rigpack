"""The Python floor of the test product's package (SPEC R16, ADR 0024)."""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools'))

import check_coverage  # noqa: E402

PATTERN = 'products/testkit/py/python/rigpack_testkit/*'


def floors():
    return json.loads((ROOT / 'tools' / 'coverage_floors.json').read_text(encoding='utf-8'))


def report(statements, covered, branches, covered_branches):
    summary = {
        'num_statements': statements, 'covered_lines': covered,
        'num_branches': branches, 'covered_branches': covered_branches,
    }
    return {'files': {'products/testkit/py/python/rigpack_testkit/__init__.py': {'summary': summary}}}


def test_the_floors_file_has_the_testkit_package_at_90_percent_branch():
    rows = [f for f in floors()['floors'] if f['pattern'] == PATTERN]
    assert rows == [{'pattern': PATTERN, 'kind': 'branch', 'min': 90}]
    assert any(f['pattern'] == 'tools/protocol_gate.py' and f['min'] == 100 for f in floors()['floors'])


def test_the_new_group_is_reported_and_fails_below_the_floor():
    only = {'floors': [f for f in floors()['floors'] if f['pattern'] == PATTERN]}
    rows, failures = check_coverage.evaluate(report(10, 10, 0, 0), only)
    assert [r[0] for r in rows] == ['products/testkit/py/python/rigpack_testkit/__init__.py']
    assert failures == []
    rows, failures = check_coverage.evaluate(report(10, 8, 0, 0), only)
    assert len(failures) == 1 and '< floor 90' in failures[0]
    # a package that no test imported is a failure, not a pass
    _, failures = check_coverage.evaluate({'files': {}}, only)
    assert len(failures) == 1 and 'no measured file' in failures[0]


def test_the_rust_floors_have_no_group_for_the_binding_crates():
    names = ' '.join(f['name'] for f in floors()['rust']['floors'])
    assert 'rigpack-py' not in names and 'testkit' not in names
    assert 'no Rust floor' in floors()['comment']
