"""Keep the codec layer of docs/SWITCHOVER.md and the jayt column of docs/SEED.md's Mapping table in step."""
import pathlib
import re

DOCS = pathlib.Path(__file__).resolve().parents[2] / 'docs'
TICKS = re.compile(r'`([^`]+)`')
LINK = re.compile(r'\[`([^`]+)`\]\(SEED\.md#mapping\)')


def section(text, heading, level):
    """Body of the section whose heading line is `heading` (to the next heading of the same or higher level)."""
    lines = text.splitlines()
    mark = '#' * level + ' '
    out, inside = [], False
    for line in lines:
        if line.startswith(mark) or (inside and re.match(r'#{1,%d} ' % level, line)):
            if inside:
                break
            inside = line[len(mark):].strip().lower().startswith(heading.lower())
            continue
        if inside:
            out.append(line)
    return '\n'.join(out)


def expand(tokens):
    """Brace shorthand: path with '/', bare names, then a token that starts with '.'."""
    if len(tokens) > 2 and '/' in tokens[0] and tokens[-1].startswith('.'):
        base = tokens[0].rsplit('/', 1)[0]
        names = [tokens[0].rsplit('/', 1)[1]] + tokens[1:-1]
        return [base + '/' + n + tokens[-1] for n in names]
    return list(tokens)


def mapping_paths(seed_text):
    paths = []
    for line in section(seed_text, 'Mapping', 2).splitlines():
        if not line.startswith('|'):
            continue
        cell = line.strip().strip('|').split('|')[0]
        tokens = TICKS.findall(cell)
        if tokens:
            paths.extend(expand(tokens))
    return paths


def switchover_sets(text):
    codec = section(text, 'Codec', 2)
    frozen = LINK.findall(codec)
    exc_body = _sub(codec, 'Seeded, not frozen')
    exceptions = []
    for line in exc_body.splitlines():
        if line.startswith('- '):
            m = TICKS.search(line)
            if m:
                exceptions.append(m.group(1))
    return frozen, exceptions


def _sub(body, heading):
    out, inside = [], False
    for line in body.splitlines():
        if line.startswith('### '):
            if inside:
                break
            inside = line[4:].strip().lower().startswith(heading.lower())
            continue
        if inside:
            out.append(line)
    return '\n'.join(out)


def drift(seed_text, switch_text):
    mapping = mapping_paths(seed_text)
    frozen, exceptions = switchover_sets(switch_text)
    problems = []
    dups = sorted({p for p in frozen if frozen.count(p) > 1})
    if dups:
        problems.append('duplicate frozen paths: %s' % dups)
    f, m, e = set(frozen), set(mapping), set(exceptions)
    if f - m:
        problems.append('frozen but not in the SEED mapping: %s' % sorted(f - m))
    if m - f - e:
        problems.append('in the SEED mapping but neither frozen nor an exception: %s' % sorted(m - f - e))
    if f & e:
        problems.append('both frozen and an exception: %s' % sorted(f & e))
    return problems


def read(name):
    return (DOCS / name).read_text(encoding='utf-8')


def test_real_files_do_not_drift():
    assert drift(read('SEED.md'), read('SWITCHOVER.md')) == []


def test_real_files_freeze_the_mapping_paths_but_the_cargo_toml_exception():
    frozen, exceptions = switchover_sets(read('SWITCHOVER.md'))
    assert frozen and len(frozen) == len(set(frozen))
    assert set(frozen) == set(mapping_paths(read('SEED.md'))) - set(exceptions)
    assert exceptions == ['Cargo.toml']


def test_schema_row_expands_to_nine_paths():
    paths = mapping_paths(read('SEED.md'))
    schemas = [p for p in paths if p.startswith('spec/schema/') and p != 'spec/schema/radio.schema.json']
    names = 'common fields enums undecoded findings check normalisation normalisation_case version'.split()
    assert schemas == ['spec/schema/%s.schema.json' % n for n in names]


def test_expand_brace_and_single():
    assert expand(['a/b/x', 'y', 'z', '.rs']) == ['a/b/x.rs', 'a/b/y.rs', 'a/b/z.rs']
    assert expand(['a/b.rs']) == ['a/b.rs']


SEED = '''# Seed

intro

## Mapping

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `a/one.rs` | `r/one.rs` | x |
| `a/s/p`, `q` `.json` | `r/` | y |
| `Cargo.toml` | `Cargo.toml` | z |
| (new) | `new.json` | n |

## Other

| `ignored.rs` | x |
'''


def switch(frozen, exceptions):
    links = '\n'.join('- [`%s`](SEED.md#mapping)' % p for p in frozen)
    exc = '\n'.join('- `%s`: reason' % p for p in exceptions)
    return '# S\n\n## Codec layer\n\n### Frozen jayt paths\n\n%s\n\n### Seeded, not frozen\n\n%s\n\n## Comms layer\n\n- [`other.rs`](SEED.md#mapping)\n' % (links, exc)


GOOD = ['a/one.rs', 'a/s/p.json', 'a/s/q.json']


def test_synthetic_ok():
    assert drift(SEED, switch(GOOD, ['Cargo.toml'])) == []


def test_synthetic_missing_from_switchover():
    out = drift(SEED, switch(GOOD[:2], ['Cargo.toml']))
    assert len(out) == 1 and 'a/s/q.json' in out[0]


def test_synthetic_extra_in_switchover():
    out = drift(SEED, switch(GOOD + ['x/extra.rs'], ['Cargo.toml']))
    assert len(out) == 1 and 'x/extra.rs' in out[0]


def test_synthetic_missing_exception():
    out = drift(SEED, switch(GOOD, []))
    assert len(out) == 1 and 'Cargo.toml' in out[0]


def test_synthetic_path_in_both_sets():
    out = drift(SEED, switch(GOOD + ['Cargo.toml'], ['Cargo.toml']))
    assert any('both frozen and an exception' in p for p in out)


def test_synthetic_duplicate():
    out = drift(SEED, switch(GOOD + ['a/one.rs'], ['Cargo.toml']))
    assert len(out) == 1 and 'duplicate' in out[0]
