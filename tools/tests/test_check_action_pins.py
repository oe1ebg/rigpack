import importlib.util
import pathlib

SPEC = importlib.util.spec_from_file_location(
    'check_action_pins', pathlib.Path(__file__).resolve().parents[1] / 'check_action_pins.py')
pins = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(pins)

SHA = '11d5960a326750d5838078e36cf38b85af677262'


def problems(tmp_path, text):
    p = tmp_path / 'w.yml'
    p.write_text(text, encoding='utf-8')
    return pins.check(p)


def test_every_action_needs_a_full_sha_with_a_version_comment(tmp_path):
    assert problems(tmp_path, '      - uses: actions/checkout@%s # v4.4.0\n' % SHA) == []
    assert problems(tmp_path, '      - uses: astral-sh/setup-uv@%s # v10.3.2\n' % SHA) == []


def test_github_owned_actions_are_no_exception(tmp_path):
    for ref in ('actions/checkout@v4', 'github/codeql-action/init@v3', 'actions/cache@main'):
        found = problems(tmp_path, '      - uses: %s\n' % ref)
        assert [why for _, _, why in found] == ['action must be pinned to a full commit SHA'], ref


def test_a_sha_without_version_comment_and_a_missing_version_are_refused(tmp_path):
    assert [w for _, _, w in problems(tmp_path, '  - uses: actions/checkout@%s\n' % SHA)] == [
        'add the version as a trailing comment, e.g. "# v1.2.3"']
    assert [w for _, _, w in problems(tmp_path, '  - uses: actions/checkout\n')] == ['no version at all']


def test_local_and_docker_actions_are_left_alone(tmp_path):
    assert problems(tmp_path, '  - uses: ./.github/actions/x\n  - uses: docker://alpine:3\n') == []


def test_the_repository_workflows_pass():
    root = pathlib.Path(__file__).resolve().parents[2]
    for path in sorted((root / '.github').rglob('*.yml')):
        assert pins.check(path) == [], path


def test_the_staged_workflow_passes():
    root = pathlib.Path(__file__).resolve().parents[2]
    staged = sorted((root / 'tools' / 'release').glob('*.yml'))
    assert staged
    for path in staged:
        assert pins.check(path) == [], path
    assert set(staged) <= set(pins.workflow_files(root))


def test_main_reports_a_bad_pin_in_a_staged_file(tmp_path, capsys):
    staged = tmp_path / 'tools' / 'release'
    staged.mkdir(parents=True)
    (staged / 'x.yml').write_text('      - uses: actions/checkout@v4\n', encoding='utf-8')
    assert pins.main(tmp_path) == 1
    out = capsys.readouterr().out
    assert str(pathlib.Path('tools') / 'release' / 'x.yml') in out
    assert 'action pins: 1 problem(s)' in out


def test_main_passes_on_the_real_checkout(capsys):
    assert pins.main() == 0
    assert 'action pins: 0 problem(s)' in capsys.readouterr().out
