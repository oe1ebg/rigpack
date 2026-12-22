"""No public API of the kit takes a spec, a pack or an allowlist at run time, and no kit crate reads the
environment outside a named list (R7.8).

The scan covers every public surface of the kit: the CLI options, the MCP tool input properties, the binding
dictionary, and the exported functions of the Python, wasm and JS bindings. A compiled-in pack is selected by its id
(a text argument); a spec, a dictionary, a pack object or an allowlist is never an argument. The extractors read the
sources as text, so a unit case over a planted sample shows that each one finds a violation.
"""
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[2]
KIT_CRATES = ['rigpack-spec', 'rigpack-codec', 'rigpack-proto', 'rigpack-io', 'rigpack-cli', 'rigpack-py',
              'rigpack-wasm']

# Environment reads that a kit crate may keep, each with its reason. Nothing else reads a variable.
ENV_EXCEPTIONS = {
    'crates/rigpack-cli/src/backup_dir.rs': 'the three standard variables that locate the user backup folder (ADR 0022)',
    'crates/rigpack-cli/src/secret.rs': 'the one variable that a run names itself with --secret-env NAME (ADR 0040)',
}
# Not a kit crate, so not scanned: the hook for extra data signatures is read by tools/check_no_radio_data.py only.
ENV_EXCEPTIONS_OUTSIDE_THE_CRATES = {'RIGPACK_EXTRA_SIGNATURES': 'the extra data signatures hook (tools/)'}

ENV_READ = re.compile(r'\b(?:std::)?env::(?:var|var_os|vars|vars_os)\b|\boption_env!')
FORBIDDEN_WORDS = {'spec', 'dictionary', 'allowlist', 'denylist'}
FORBIDDEN_PAIRS = {('allow', 'list'), ('deny', 'list'), ('write', 'set'), ('pack', 'object'), ('pack', 'spec'),
                   ('read', 'allowlist'), ('read', 'allow')}
# A type that is a spec, a pack object or an allowlist. A pack id is a text and passes.
FORBIDDEN_TYPE = re.compile(r'\b(?:Spec|Allowlist|GatePack|Pack|dyn\s+\w*Pack\w*)\b')


def words(name):
    spaced = re.sub(r'([a-z0-9])([A-Z])', r'\1 \2', name)
    return [w.lower() for w in re.split(r'[^A-Za-z0-9]+', spaced) if w]


def bad_name(name):
    ws = words(name)
    return bool(set(ws) & FORBIDDEN_WORDS) or any(pair in FORBIDDEN_PAIRS for pair in zip(ws, ws[1:]))


def violations(arguments):
    """The (surface, name, type) triples that name or type a spec, a pack object or an allowlist."""
    return [a for a in arguments if bad_name(a[1]) or FORBIDDEN_TYPE.search(a[2] or '')]


def balanced(text, start):
    """The text between the bracket at text[start] and its partner."""
    pairs = {'(': ')', '{': '}', '[': ']'}
    close, depth = pairs[text[start]], 0
    for i in range(start, len(text)):
        if text[i] in pairs:
            depth += 1
        elif text[i] in pairs.values():
            depth -= 1
            if depth == 0:
                return text[start + 1:i]
    raise ValueError('unbalanced ' + close)


def split_top(text):
    """Split a parameter list at the commas that are not inside a bracket or an angle bracket."""
    parts, depth, cur = [], 0, ''
    for ch in text:
        if ch in '([{<':
            depth += 1
        elif ch in ')]}>' and not (ch == '>' and cur.endswith('-')):
            depth -= 1
        if ch == ',' and depth == 0:
            parts.append(cur)
            cur = ''
        else:
            cur += ch
    if cur.strip():
        parts.append(cur)
    return [p.strip() for p in parts if p.strip()]


def is_test_source(path):
    return path.name.endswith('tests.rs') or 'tests' in path.relative_to(ROOT).parts


def kit_sources(crate):
    base = ROOT / 'crates' / crate / 'src'
    return [p for p in sorted(base.rglob('*.rs')) if not is_test_source(p)]


# --- extractors: each returns (surface, name, type) triples ----------------------------------------------------------

def cli_arguments(text, surface='cli'):
    names = re.findall(r'ArgSpec::\w+\(\s*"([a-z0-9-]+)"', text)
    names += re.findall(r'\bname:\s*"([a-z0-9-]+)"', text)
    return [(surface, n, '') for n in names]


def mcp_arguments(text, surface='mcp'):
    names = re.findall(r'\(\s*"([A-Za-z0-9_]+)"\s*,\s*(?:json!|[a-z_]+)\(', text)
    names += re.findall(r'"properties":\s*\{\s*"([A-Za-z0-9_]+)"\s*:', text)
    return [(surface, n, '') for n in names]


def dictionary_arguments(doc):
    return [('binding dictionary ' + fn, a['name'], str(a.get('type', '')))
            for fn, f in doc['functions'].items() for a in f.get('args', [])]


def python_arguments(text, surface='python'):
    out = []
    for m in re.finditer(r'#\[pyfunction\]', text):
        rest = text[m.end():]
        sig = re.search(r'#\[pyo3\(signature\s*=\s*\(', rest)
        head = re.search(r'\bfn\s+(\w+)', rest)
        if sig and head and sig.start() < head.start():
            for p in split_top(balanced(rest, sig.end() - 1)):
                if p != '*':
                    out.append((surface + ' ' + head.group(1), re.split(r'[=:]', p.lstrip('*'))[0].strip(), ''))
        if head:
            args = rest.index('(', head.end())
            for p in split_top(balanced(rest, args)):
                if ':' in p and not p.startswith(('py:', 'self')):
                    name, _, typ = p.partition(':')
                    out.append((surface + ' ' + head.group(1), name.strip(), typ))
    return out


def wasm_arguments(text, surface='wasm'):
    out = []
    for m in re.finditer(r'#\[wasm_bindgen[^\]]*\]', text):
        head = re.search(r'\bpub\s+(?:async\s+)?fn\s+(\w+)', text[m.end():])
        if not head:
            continue
        args = text.index('(', m.end() + head.end() - 1)
        for p in split_top(balanced(text, args)):
            if ':' in p:
                name, _, typ = p.partition(':')
                out.append((surface + ' ' + head.group(1), name.strip(), typ))
    return out


def js_arguments(text, surface='js'):
    text = re.sub(r'/\*.*?\*/', '', text, flags=re.S)
    text = re.sub(r'(?m)^\s*//.*$', '', text)
    out = []
    for m in re.finditer(r'export\s+(?:async\s+)?function\s+(\w+)\s*(?:<[^>(]*>)?\s*\(', text):
        for p in split_top(balanced(text, m.end() - 1)):
            name, _, typ = p.partition(':')
            out.append((surface + ' ' + m.group(1), name.strip().rstrip('?'), typ))
    for m in re.finditer(r'export\s+interface\s+(\w*Options)\s*(?:extends[^{]*)?\{', text):
        for member in split_top(balanced(text, m.end() - 1).replace(';', ',').replace('\n', ' ')):
            name, _, typ = member.partition(':')
            name = re.sub(r'^readonly\s+', '', name.strip()).rstrip('?')
            if name and not name.startswith(('/', '*')):
                out.append((surface + ' ' + m.group(1), name, typ))
    return out


def env_reads(sources):
    """The files (as a path under the repository) that hold an environment read, with their number of reads."""
    found = {}
    for path in sources:
        n = len(ENV_READ.findall(path.read_text(encoding='utf-8')))
        if not n:
            continue
        try:
            key = path.relative_to(ROOT).as_posix()
        except ValueError:
            key = path.name  # a planted file outside the repository
        found[key] = n
    return found


def read(rel):
    return (ROOT / rel).read_text(encoding='utf-8')


def all_surfaces():
    out = []
    for p in sorted((ROOT / 'crates/rigpack-cli/src').glob('*.rs')) + \
            sorted((ROOT / 'products/testkit/cli/src').rglob('*.rs')):
        if not is_test_source(p):
            out += cli_arguments(p.read_text(encoding='utf-8'), 'cli ' + p.name)
    for name in ('mcp.rs', 'mcp_write.rs'):
        out += mcp_arguments(read('crates/rigpack-cli/src/' + name), 'mcp ' + name)
    out += dictionary_arguments(json.loads(read('spec/dictionary/binding_api.json')))
    for p in kit_sources('rigpack-py'):
        out += python_arguments(p.read_text(encoding='utf-8'), 'python ' + p.name)
    for p in kit_sources('rigpack-wasm'):
        out += wasm_arguments(p.read_text(encoding='utf-8'), 'wasm ' + p.name)
    for p in sorted((ROOT / 'packages/rigpack-js/src').rglob('*.ts')):
        out += js_arguments(p.read_text(encoding='utf-8'), 'js ' + p.name)
    return out


# --- the scan of the repository ------------------------------------------------------------------------------------

def test_every_surface_is_scanned_and_none_takes_a_spec_a_pack_or_an_allowlist():
    arguments = all_surfaces()
    surfaces = {a[0].split(' ')[0] for a in arguments}
    assert surfaces == {'cli', 'mcp', 'binding', 'python', 'wasm', 'js'}, surfaces
    # the extractors see real names, so an empty result cannot pass
    names = {a[1] for a in arguments}
    assert {'backup-dir', 'confirm-variant', 'allowUnverified', 'allow_unverified', 'data', 'pack'} <= names
    assert violations(arguments) == []


def test_a_pack_is_selected_by_its_id_only():
    # the arguments named pack or radio are texts, never an object
    assert violations([('cli', 'pack', ''), ('python f', 'pack', ' Option<&str>'), ('js f', 'pack', ' string')]) == []
    assert violations([('python f', 'pack', ' &dyn Pack')]) != []


def test_the_name_and_type_rules():
    for name in ('spec', 'specJson', 'dictionary', 'allowlist', 'read_allowlist', 'write_set', 'writeSet',
                 'deny-list', 'allow_list', 'packObject'):
        assert bad_name(name), name
    for name in ('allow-unverified', 'allowUnverified', 'allow_secret_change', 'confirm_variant', 'pack', 'radio',
                 'options', 'secret', 'data', 'backup-dir'):
        assert not bad_name(name), name
    for typ in ('&Spec', 'Box<dyn Pack>', '&dyn GatePack', 'Allowlist', ' &Pack'):
        assert FORBIDDEN_TYPE.search(typ), typ
    for typ in ('PackOptions', 'string', '&str', 'JsValue', 'Option<String>'):
        assert not FORBIDDEN_TYPE.search(typ), typ


# --- a planted sample for each extractor ---------------------------------------------------------------------------

def test_a_planted_sample_is_found_on_every_surface():
    cli = 'ArgSpec::option(\n    "read-allowlist",\n    FILE,\n    "help",\n)'
    assert violations(cli_arguments(cli)) != []
    assert violations(cli_arguments('ArgSpec { name: "spec", short: None }')) != []
    mcp = 'props(vec![("write_set", json!({"type": "array"}))], &[])'
    assert violations(mcp_arguments(mcp)) != []
    assert violations(mcp_arguments('json!({"properties": {"dictionary": {"type": "object"}}})')) != []
    doc = {'functions': {'f': {'args': [{'name': 'allowlist', 'type': 'json'}]}}}
    assert violations(dictionary_arguments(doc)) != []
    doc = {'functions': {'f': {'args': [{'name': 'x', 'type': 'spec'}, {'name': 'spec', 'type': 'json'}]}}}
    assert len(violations(dictionary_arguments(doc))) == 1
    py = '#[pyfunction]\n#[pyo3(signature = (data, *, spec=None))]\npub fn f(data: &[u8], spec: Option<String>) {}'
    assert violations(python_arguments(py)) != []
    py = '#[pyfunction]\npub fn f(py: Python<\'_>, data: &[u8], p: &dyn Pack) {}'
    assert [v[1] for v in violations(python_arguments(py))] == ['p']
    wasm = '#[wasm_bindgen(js_name = f)]\npub fn f(data: &[u8], allowlist: JsValue) -> Result<(), JsValue> { Ok(()) }'
    assert violations(wasm_arguments(wasm)) != []
    wasm = '#[wasm_bindgen]\npub fn f(data: &[u8], x: &Spec) {}'
    assert violations(wasm_arguments(wasm)) != []
    js = 'export function f(bytes: Uint8Array, opts?: { pack: string }, writeSet?: string[]): void {}'
    assert [v[1] for v in violations(js_arguments(js))] == ['writeSet']
    js = 'export interface BuildOptions {\n  /** a, b */\n  readonly template?: Uint8Array;\n  spec?: object;\n}'
    assert [v[1] for v in violations(js_arguments(js))] == ['spec']
    # a clean sample on each surface finds nothing
    assert violations(js_arguments('export function f(bytes: Uint8Array, pack: string): void {}')) == []
    assert violations(python_arguments('#[pyfunction]\n#[pyo3(signature = (data, *, pack=None))]\n'
                                       'pub fn f(data: &[u8], pack: Option<&str>) {}')) == []


# --- the environment reads -----------------------------------------------------------------------------------------

def test_only_the_named_exceptions_read_the_environment():
    found = env_reads([p for crate in KIT_CRATES for p in kit_sources(crate)])
    assert set(found) == set(ENV_EXCEPTIONS), found
    # one read of the named variable and of the three standard variables: a second read in a file needs a decision
    assert found['crates/rigpack-cli/src/secret.rs'] == 1
    assert 1 <= found['crates/rigpack-cli/src/backup_dir.rs'] <= 3
    assert all(ENV_EXCEPTIONS.values()) and all(ENV_EXCEPTIONS_OUTSIDE_THE_CRATES.values())


def test_a_planted_read_outside_the_exceptions_is_found(tmp_path):
    planted = tmp_path / 'lib.rs'
    planted.write_text('fn f() { let _ = std::env::var("X"); }\n', encoding='utf-8')
    assert set(env_reads([planted])) == {'lib.rs'}
    for text in ('fn f() { env::var_os("X"); }', 'fn f() { std::env::vars(); }', 'const A: Option<&str> = option_env!("A");'):
        planted.write_text(text, encoding='utf-8')
        assert env_reads([planted]) == {'lib.rs': 1}, text
    planted.write_text('fn f() { let _ = std::env::temp_dir(); let _ = std::env::args(); let _ = env!("A"); }\n',
                       encoding='utf-8')
    assert env_reads([planted]) == {}
