"""Unit tier: the WebAssembly binding holds no radio access and no radio fact (SPEC R12, ADR 0025).

Reads the manifests and sources of the two wasm crates and the rigpack-js package. Data-free.
"""
import json
import pathlib
import re
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
WASM_CRATES = [ROOT / "crates" / "rigpack-wasm", ROOT / "products" / "testkit" / "wasm"]
PACKAGE = ROOT / "packages" / "rigpack-js"
# crates that reach a transport or another binding: the wasm binding must not depend on them. rigpack-io (the session
# core) and rigpack-proto are allowed, with the transport features of rigpack-io off (checked below).
RADIO_CRATES = {"rigpack-cli", "rigpack-py"}
TRANSPORT_FEATURES = {"serial", "usb"}
RADIO_WORDS = re.compile(r"serialport|webserial|navigator\.serial|navigator\.usb|/dev/tty|run_session|read_allowlist", re.I)


def manifest(crate):
    return tomllib.loads((crate / "Cargo.toml").read_text(encoding="utf-8"))


def sources(base, suffixes):
    skip = {"node_modules", "dist", "wasm-pkg"}
    for p in base.rglob("*"):
        if p.is_file() and p.suffix in suffixes and not skip & set(p.relative_to(base).parts):
            yield p


def test_the_wasm_crates_do_not_depend_on_the_radio_crates():
    for crate in WASM_CRATES:
        deps = set()
        for table in ("dependencies", "dev-dependencies", "build-dependencies"):
            deps |= set(manifest(crate).get(table, {}))
        assert not deps & RADIO_CRATES, crate


def test_the_wasm_crates_use_the_session_core_without_a_transport():
    for crate in WASM_CRATES:
        for table in ("dependencies", "dev-dependencies", "build-dependencies"):
            dep = manifest(crate).get(table, {}).get("rigpack-io")
            if dep is None:
                continue
            assert isinstance(dep, dict) and dep.get("default-features") is False, crate
            assert not TRANSPORT_FEATURES & set(dep.get("features", [])), crate


def test_the_wasm_crates_are_never_published():
    for crate in WASM_CRATES:
        assert manifest(crate)["package"]["publish"] is False, crate


def test_the_wasm_sources_name_no_transport_or_gate_item():
    for crate in WASM_CRATES:
        for p in sources(crate, {".rs"}):
            assert not RADIO_WORDS.search(p.read_text(encoding="utf-8")), p


def test_the_package_sources_name_no_transport_or_gate_item():
    # the radio layer (src/radio) and the index that re-exports it are where transports live
    for p in sources(PACKAGE / "src", {".ts"}):
        rel = p.relative_to(PACKAGE / "src")
        if rel.parts[0] == "radio" or rel.name == "index.ts":
            continue
        assert not RADIO_WORDS.search(p.read_text(encoding="utf-8")), p


def test_the_package_has_no_runtime_dependency_and_stays_private():
    pkg = json.loads((PACKAGE / "package.json").read_text(encoding="utf-8"))
    assert pkg["private"] is True
    for key in ("dependencies", "optionalDependencies"):
        assert not pkg.get(key), key
    # the Node serial transport is an optional peer, never a dependency
    assert set(pkg.get("peerDependencies", {})) <= {"serialport"}
    for name in pkg.get("peerDependencies", {}):
        assert pkg["peerDependenciesMeta"][name]["optional"] is True, name
    assert list(pkg["exports"]) == ["."]


def test_unsafe_code_is_denied_in_both_wasm_crates():
    for crate in WASM_CRATES:
        assert manifest(crate)["lints"]["rust"]["unsafe_code"] == "deny", crate
