"""Unit tier for tools/check_deny_list.py (data-free)."""
import pathlib
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_deny_list  # noqa: E402

DIFF = """diff --git a/x.md b/x.md
--- a/x.md
+++ b/x.md
@@ -1 +1 @@
-old line with SECRETWORD
+new line without it
"""


def test_removed_lines_are_not_scanned():
    assert 'SECRETWORD' not in check_deny_list.added_lines(DIFF)


def test_added_lines_are_scanned():
    assert check_deny_list.added_lines(DIFF.replace('+new line without it', '+now SECRETWORD again')).endswith('SECRETWORD again')


def test_file_header_is_not_content():
    assert '+++' not in check_deny_list.added_lines(DIFF) and 'b/x.md' not in check_deny_list.added_lines(DIFF)


def test_patterns_come_from_the_environment_split_on_newline_and_bar(monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'alpha|beta\n\n gamma ')
    assert [p.pattern for p in check_deny_list.patterns()] == ['alpha', 'beta', 'gamma']
    monkeypatch.delenv('RIGPACK_DENY_LIST')
    assert check_deny_list.patterns() == []


def test_scan_is_case_insensitive_and_reports_line_numbers_only(monkeypatch):
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'secret')
    hits = check_deny_list.scan([('a.txt', 'ok\nSecretWord\n'), ('b.txt', 'fine')], check_deny_list.patterns())
    assert hits == ['a.txt:2']


def test_an_empty_list_is_an_error(monkeypatch, capsys):
    monkeypatch.delenv('RIGPACK_DENY_LIST', raising=False)
    assert check_deny_list.main([]) == 2
    assert 'RIGPACK_DENY_LIST' in capsys.readouterr().err


def test_main_over_tracked_files_and_the_staged_diff(tmp_path, monkeypatch, capsys):
    def git(*a):
        subprocess.run(['git', *a], cwd=tmp_path, check=True, capture_output=True)
    git('init', '-q')
    git('config', 'user.email', 'a@b.c')
    git('config', 'user.name', 'n')
    (tmp_path / 'f.txt').write_text('clean\n', encoding='utf-8')
    git('add', 'f.txt')
    git('commit', '-q', '-m', 'x', '--no-gpg-sign')
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv('RIGPACK_DENY_LIST', 'forbidden')
    assert check_deny_list.main([]) == 0
    (tmp_path / 'f.txt').write_text('clean\nforbidden\n', encoding='utf-8')
    git('add', 'f.txt')
    assert check_deny_list.main(['--diff']) == 1
    assert 'deny-list hit' in capsys.readouterr().out
    git('commit', '-q', '-m', 'y', '--no-gpg-sign')
    assert check_deny_list.main([]) == 1
