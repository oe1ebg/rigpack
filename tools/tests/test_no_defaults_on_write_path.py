"""Writes to a radio never use defaults (ADR 0018, docs/SAFETY.md, SPEC R10): the sans-IO protocol crate and the I/O
crate never name the build-from-defaults, merge-into-template or convert API of rigpack-codec. A write sends the changed
blocks of a full backup that was read first; it never sends a built default."""
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ('crates/rigpack-proto/src', 'crates/rigpack-io/src')
FORBIDDEN = re.compile(r'\b(build_from_defaults|merge_into_template|ConvertBase)\b|\bKit\s*::\s*convert\b|\.convert\s*\(|rigpack_codec\s*::\s*(defaults|convert|template)\b')


def offending(roots):
    """(path, line number, text) of every source line under the roots that names the forbidden API."""
    found = []
    for root in roots:
        for p in sorted(pathlib.Path(root).rglob('*.rs')):
            for n, line in enumerate(p.read_text(encoding='utf-8').splitlines(), 1):
                if FORBIDDEN.search(line):
                    found.append((p.as_posix(), n, line.strip()))
    return found


def test_the_protocol_and_io_crates_do_not_name_the_defaults_merge_or_convert_api():
    assert offending([ROOT / c for c in CRATES]) == []


def test_the_scan_finds_each_forbidden_name(tmp_path):
    names = ['kit.build_from_defaults(a)', 'kit.merge_into_template(t, d)', 'use rigpack_codec::ConvertBase;',
             'Kit::convert(x)', 'k.convert(&s, p, f, &b)', 'use rigpack_codec::defaults::Params;',
             'use rigpack_codec::template;']
    (tmp_path / 'a.rs').write_text('\n'.join(names) + '\nfn fine() {}\n', encoding='utf-8')
    assert [n for _, n, _ in offending([tmp_path])] == list(range(1, len(names) + 1))


def test_the_safety_document_states_the_rule():
    text = (ROOT / 'docs' / 'SAFETY.md').read_text(encoding='utf-8')
    assert 'never builds from defaults' in text
    assert 'ADR 0018' in text
