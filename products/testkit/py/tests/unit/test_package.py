"""The package: layout, version, exported names, stubs, the contract of the dictionary and the source rules."""
import ast
import inspect
import pathlib
import re

import pytest

import rigpack_testkit as pkg
from rigpack_testkit import _testkit
from support import ROOT, dictionary, workspace_version

PY = pathlib.Path(__file__).resolve().parents[2]
PACKAGE = PY / "python" / "rigpack_testkit"
RIGPACK_PY_SRC = ROOT / "crates" / "rigpack-py" / "src"
TESTKIT_SRC = PY / "src"
RADIO = {"ports", "read", "read_diagnostic", "read_record", "files_list", "files_export", "device_info", "write", "restore", "identify", "capture_export", "capture_import"}
LOOKUP = {"dict_lookup", "dict_search", "spec_version", "command_describe", "classify_ports", "link_settings", "channel_lists"}


def available():
    """The available functions: every one is exported by the Python shell (no function has a `shells` key)."""
    return {n for n, f in dictionary()["functions"].items() if f["status"] == "available"}


def with_shells_key():
    return {n for n, f in dictionary()["functions"].items() if "shells" in f}


def planned():
    return {n for n, f in dictionary()["functions"].items() if f["status"] == "planned"}


def error_classes():
    return {n for n in pkg.__all__ if isinstance(getattr(pkg, n), type) and issubclass(getattr(pkg, n), Exception)}


def test_the_package_has_its_files():
    for name in ("__init__.py", "_testkit.pyi", "py.typed"):
        assert (PACKAGE / name).is_file(), name


def test_the_version_is_the_workspace_version():
    text = (PY / "pyproject.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', text, re.M)
    assert m and m.group(1) == workspace_version()
    assert pkg.__version__ == workspace_version()


def test_the_pyproject_has_no_serial_extra_and_no_publish_configuration():
    text = (PY / "pyproject.toml").read_text(encoding="utf-8")
    assert "pyserial" not in text
    assert not re.search(r"^serial\s*=", text, re.M)
    assert "[project.optional-dependencies]" not in text
    assert "twine" not in text and "[tool.maturin.publish" not in text
    assert 'name = "rigpack-testkit"' in text
    # no cargo feature is switched on for the wheel
    assert not re.search(r"^\s*features\s*=", text, re.M)


def test_the_public_names_are_exactly_the_expected_set():
    kinds = {e["name"] for e in dictionary()["error_kinds"]}
    assert len(kinds) == 12
    expected = available() | RADIO | {"__version__", "RigpackError"} | {n for n in dir(_testkit) if n.endswith("Error")}
    assert set(pkg.__all__) == expected
    assert len({n for n in pkg.__all__ if n.endswith("Error")}) == 13
    assert len(pkg.__all__) == len(set(pkg.__all__))
    for name in pkg.__all__:
        assert hasattr(pkg, name), name


def test_the_available_functions_are_exported_and_the_planned_ones_are_not():
    assert len(available()) == 29
    assert planned() == set()
    assert with_shells_key() == set()
    for name in available():
        assert callable(getattr(pkg, name)), name
    for name in planned():
        assert not hasattr(pkg, name), name
        assert not hasattr(_testkit, name), name
        assert name not in pkg.__all__


def test_there_is_no_machine_and_no_function_that_takes_frames():
    forbidden = {"start", "feed", "tick", "disconnected"}
    for name in dir(_testkit):
        low = name.lower()
        assert "machine" not in low and "frame" not in low, name
        assert name not in forbidden, name
    for name in pkg.__all__:
        obj = getattr(pkg, name)
        for attr in forbidden:
            assert not hasattr(obj, attr), (name, attr)


def stub_tree():
    return ast.parse((PACKAGE / "_testkit.pyi").read_text(encoding="utf-8"))


def stub_names():
    names = set()
    for node in stub_tree().body:
        if isinstance(node, (ast.FunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            names.add(node.target.id)
    return names - {"Buffer", "Document", "PathLike"}


def test_all_equals_the_names_of_the_stub():
    assert set(pkg.__all__) == stub_names()


def stub_signature(fn: ast.FunctionDef):
    a = fn.args
    rows = []
    positional = a.posonlyargs + a.args
    defaults = [None] * (len(positional) - len(a.defaults)) + list(a.defaults)
    for arg, d in zip(positional, defaults):
        rows.append((arg.arg, "POSITIONAL_OR_KEYWORD", ast.literal_eval(d) if d is not None else inspect.Parameter.empty))
    for arg, d in zip(a.kwonlyargs, a.kw_defaults):
        rows.append((arg.arg, "KEYWORD_ONLY", ast.literal_eval(d) if d is not None else inspect.Parameter.empty))
    return rows


def native_signature(fn):
    return [(p.name, p.kind.name, p.default) for p in inspect.signature(fn).parameters.values()]


def test_every_stub_signature_has_the_parameters_of_the_native_function():
    functions = [n for n in stub_tree().body if isinstance(n, ast.FunctionDef)]
    assert {f.name for f in functions} == available() | RADIO
    for fn in functions:
        assert stub_signature(fn) == native_signature(getattr(_testkit, fn.name)), fn.name


def test_read_and_write_have_the_listed_parameters():
    # `model` is not in the specification's list: the shell's read command requires it (see the notes of the change)
    assert [p[0] for p in native_signature(pkg.read)] == ["radio", "model", "port", "out", "backup_dir", "force", "mode", "secret", "secret_env"]
    assert [p[0] for p in native_signature(pkg.write)] == [
        "path", "radio", "port", "live", "backup_dir", "all_blocks", "confirm_variant", "host_name", "adapter_address", "allow_unverified", "clone", "allow_secret_change", "operator_values", "secret", "secret_env", "expected_plan"
    ]
    assert native_signature(pkg.ports) == [("include_all", "KEYWORD_ONLY", False)]
    assert [p[0] for p in native_signature(pkg.identify)] == ["radio", "port"]
    assert native_signature(pkg.identify) == [
        ("radio", "POSITIONAL_OR_KEYWORD", None),
        ("port", "KEYWORD_ONLY", None),
    ]


def test_read_diagnostic_and_read_record_have_the_cli_parameters():
    assert native_signature(pkg.read_diagnostic) == [
        ("radio", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("model", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("region", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("port", "KEYWORD_ONLY", None),
        ("backup_dir", "KEYWORD_ONLY", None),
    ]
    assert native_signature(pkg.read_record) == [
        ("radio", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("model", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("id", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("sub", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("port", "KEYWORD_ONLY", None),
    ]


def test_files_list_and_files_export_have_the_cli_parameters():
    assert native_signature(pkg.files_list) == [
        ("radio", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("model", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("port", "KEYWORD_ONLY", None),
    ]
    assert native_signature(pkg.files_export) == [
        ("radio", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("model", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("entry", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("out_dir", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("port", "KEYWORD_ONLY", None),
    ]
    # the kit has no delete or write of a radio file
    assert not [n for n in dir(pkg) if "file" in n and ("delete" in n or "write" in n)]


def test_device_info_has_the_cli_parameters():
    assert native_signature(pkg.device_info) == [
        ("radio", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("model", "POSITIONAL_OR_KEYWORD", inspect.Parameter.empty),
        ("port", "KEYWORD_ONLY", None),
        ("include_private", "KEYWORD_ONLY", False),
    ]


def test_confirm_variant_is_keyword_only_and_false_by_default():
    sig = {n: (k, d) for n, k, d in native_signature(pkg.write)}
    assert sig["confirm_variant"] == ("KEYWORD_ONLY", False)
    with pytest.raises(TypeError):
        pkg.write("image.bin", None, None, False, None, False, True)
    stub = [f for f in stub_tree().body if isinstance(f, ast.FunctionDef) and f.name == "write"][0]
    assert "confirm_variant" in [a.arg for a in stub.args.kwonlyargs]


def test_the_dictionary_arguments_are_the_arguments_of_the_functions():
    for name in sorted(available()):
        spec = dictionary()["functions"][name]["args"]
        params = native_signature(getattr(pkg, name))
        names = [p[0] for p in params]
        for arg in spec:
            if arg["name"] in names:
                continue
            # the one rename: the dictionary's `to_pack` is spelled the same; nothing is left out silently
            raise AssertionError(f"{name}: argument {arg['name']} is not a parameter")
        for arg in spec:
            if arg.get("optional"):
                kind = dict((p[0], p[1]) for p in params)[arg["name"]]
                # (the one positional optional argument: `settings_get(document, setting=None, *, template=None)`)
                assert kind == "KEYWORD_ONLY" or (name, arg["name"]) == ("settings_get", "setting"), (name, arg["name"])
                default = dict((p[0], p[2]) for p in params)[arg["name"]]
                if "default" not in arg:
                    assert default is None, (name, arg["name"])
                    continue
                # `limit=None` means the dictionary's default of 50 (ADR 0031)
                assert default == arg["default"] or (arg["name"] == "limit" and default is None), (name, arg["name"])


def test_the_exception_classes_are_the_error_kinds_of_the_dictionary():
    kinds = {e["name"] for e in dictionary()["error_kinds"]}
    subclasses = error_classes() - {"RigpackError"}
    assert {getattr(pkg, n).kind for n in subclasses} == kinds
    assert len(subclasses) == len(kinds)
    for n in subclasses:
        assert issubclass(getattr(pkg, n), pkg.RigpackError)
    assert issubclass(pkg.RigpackError, Exception)
    assert pkg.ParseError.__module__ == "rigpack_testkit._testkit"


def sources(root: pathlib.Path):
    return {p: p.read_text(encoding="utf-8") for p in sorted(root.rglob("*.rs"))}


def test_only_the_binding_crates_deny_unsafe_code():
    denied = set()
    for manifest in ROOT.rglob("Cargo.toml"):
        parts = set(manifest.relative_to(ROOT).parts)
        if parts & {"target", ".venv", "node_modules"}:
            continue
        text = "\n".join(l for l in manifest.read_text(encoding="utf-8").splitlines() if not l.lstrip().startswith("#"))
        if re.search(r'unsafe_code\s*=\s*"deny"', text):
            denied.add(manifest.parent.relative_to(ROOT).as_posix())
    # the Python binding and its test product, the WebAssembly binding and its test product (ADR 0024, ADR 0025)
    assert denied == {"crates/rigpack-py", "products/testkit/py", "crates/rigpack-wasm", "products/testkit/wasm"}
    assert 'unsafe_code = "forbid"' in (ROOT / "Cargo.toml").read_text(encoding="utf-8")


def test_the_binding_sources_load_nothing_at_run_time():
    for root in (RIGPACK_PY_SRC, TESTKIT_SRC):
        for path, text in sources(root).items():
            code = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))
            assert "env::var" not in code and "std::env" not in code, path
            if path.name != "fake.rs":
                assert "fs::read" not in code and "File::open" not in code, path
            # no public function takes a spec, a pack or an allowlist; the lookup functions take a pack *id* that
            # only selects among the compiled packs (ADR 0031)
            for m in re.finditer(r"pub fn (\w+)(?:<[^>]*>)?\(([^)]*)\)", code, re.S):
                if m.group(1) in LOOKUP | {"document_schema", "validate_document"}:
                    continue
                for param in re.findall(r"\b(\w+)\s*:", m.group(2)):
                    assert param not in {"spec", "pack", "allowlist", "read_allowlist", "write_set", "gate", "dictionary"}, (path, param)


def test_radio_calls_go_only_through_run_with():
    radio = (RIGPACK_PY_SRC / "radio.rs").read_text(encoding="utf-8")
    assert radio.count("run_with(") == 1
    for path, text in sources(RIGPACK_PY_SRC).items():
        code = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))
        for word in ("Opener", "PacketOpener", "Driver", "run_session", "Transport", "Machine"):
            assert not re.search(rf"\b{word}\b", code), (path, word)
        assert "rigpack_io" not in text and "rigpack_proto" not in text, path
    # the argument vector is made of fixed option names and typed values
    options = re.findall(r'pub const \w+: &str = "(--[a-z-]+)"', radio)
    assert set(options) == {"--json", "--all", "--port", "--radio", "--model", "--out", "--backup-dir", "--force", "--mode", "--live", "--all-blocks", "--confirm-variant", "--allow-unverified", "--host-name", "--adapter-address", "--clone", "--allow-secret-change", "--operator-value", "--set", "--region", "--id", "--sub", "--entry", "--out-dir", "--include-private", "--secret-env", "--expected-plan"}
    assert set(re.findall(r'"(ports|read|read-diagnostic|read-record|write|restore|identify)"\.into\(\)', radio)) == {
        "ports", "read", "read-diagnostic", "read-record", "write", "restore", "identify"
    }


def test_every_fake_item_is_behind_the_feature_and_no_feature_is_on_by_default():
    lib = (TESTKIT_SRC / "lib.rs").read_text(encoding="utf-8").splitlines()
    gate = '#[cfg(feature = "fake-radios")]'
    hits = [i for i, l in enumerate(lib) if re.search(r"\bfake\b", l) and not l.lstrip().startswith(("//", "#[cfg"))]
    assert len(hits) == 2
    for i in hits:
        assert lib[i - 1].strip() == gate, lib[i]
    assert {p.name for p in TESTKIT_SRC.glob("*.rs")} == {"lib.rs", "fake.rs"}
    manifest = (PY / "Cargo.toml").read_text(encoding="utf-8")
    assert re.search(r'^default\s*=', manifest, re.M) is None
    assert 'fake-radios = ["dep:rigpack-io"]' in manifest
    assert re.search(r'^rigpack-io\s*=.*optional = true', manifest, re.M)


def test_the_unit_tests_do_not_name_the_fixture_directory():
    word = "conform" + "ance"
    for path in (PY / "tests" / "unit").glob("*.py"):
        assert word not in path.read_text(encoding="utf-8"), path


@pytest.mark.parametrize("name", ["_testkit"])
def test_the_native_module_is_the_one_of_the_package(name):
    assert pkg.detect is _testkit.detect
