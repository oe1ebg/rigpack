"""The conformance corpus (`conformance/MANIFEST.json`) as test parameters.

Every list is built twice, from the manifest and from the directories, and the two must agree: a fixture that is
missing or that nobody listed fails a test instead of being skipped.
"""
from __future__ import annotations

import base64
import json
import pathlib
import zlib
from typing import Any, Dict, List, Tuple

from support import ROOT

CORPUS = ROOT / "conformance"
PACKS: Dict[str, Tuple[str, ...]] = {
    "toyclone": ("tcimg", "tcx", "tcb", "tcl", "tcn"),
    "toypacket": ("tpimg", "tpc", "tps", "tpn", "tpk", "tpq"),
}


def manifest() -> List[str]:
    return sorted(json.loads((CORPUS / "MANIFEST.json").read_text(encoding="utf-8"))["files"])


def json_file(path: pathlib.Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def from_manifest(pack: str, folder: str) -> List[str]:
    """The byte files of `<pack>/<folder>/` that the manifest lists, by name (without the extension)."""
    names = []
    for key in manifest():
        parts = key.split("/")
        if parts[0] == pack and parts[1] == folder and len(parts) == 3 and key.rsplit(".", 1)[-1] in PACKS[pack]:
            names.append(parts[2].rsplit(".", 1)[0])
    return sorted(names)


def from_directory(pack: str, folder: str) -> List[str]:
    return sorted(
        p.stem for p in (CORPUS / pack / folder).iterdir() if p.suffix.lstrip(".") in PACKS[pack]
    )


def byte_files(folder: str) -> List[Tuple[str, str, pathlib.Path]]:
    """(pack, name, path) of every byte file of `folder`, from the directories."""
    out = []
    for pack, exts in PACKS.items():
        for p in sorted((CORPUS / pack / folder).iterdir()):
            if p.suffix.lstrip(".") in exts:
                out.append((pack, p.stem, p))
    return out


def convert_cases() -> List[Tuple[str, str]]:
    return [(pack, d.name) for pack in PACKS for d in sorted((CORPUS / pack).glob("convert/*")) if d.is_dir()]


def convert_cases_in_manifest() -> List[Tuple[str, str]]:
    found = set()
    for key in manifest():
        parts = key.split("/")
        if len(parts) == 4 and parts[1] == "convert" and parts[3] == "case.json":
            found.add((parts[0], parts[2]))
    return sorted(found)


def driver_scenarios() -> List[Tuple[str, str]]:
    return [(pack, d.name) for pack in PACKS for d in sorted((CORPUS / pack).glob("driver/*")) if d.is_dir()]


def driver_scenarios_in_manifest() -> List[Tuple[str, str]]:
    found = set()
    for key in manifest():
        parts = key.split("/")
        if len(parts) == 4 and parts[1] == "driver":
            found.add((parts[0], parts[2]))
    return sorted(found)


def sessions(pack: str, scenario: str) -> List[str]:
    """The transcripts of a scenario in file order, as paths."""
    return [str(p) for p in sorted((CORPUS / pack / "driver" / scenario).glob("*.json"))]


def first_session(pack: str, scenario: str) -> Dict[str, Any]:
    return json_file(pathlib.Path(sessions(pack, scenario)[0]))["driver"]


def b64z_normalised(v: Any) -> Any:
    """A document with every `b64z` entry replaced by its decoded bytes: two encoders make different zlib streams."""
    if isinstance(v, dict):
        out = {}
        for k, x in v.items():
            if k == "b64z" and isinstance(x, str):
                out["decoded_hex"] = zlib.decompress(base64.b64decode(x)).hex()
            else:
                out[k] = b64z_normalised(x)
        return out
    if isinstance(v, list):
        return [b64z_normalised(i) for i in v]
    return v


def rows(findings: List[Dict[str, Any]]) -> List[Tuple[Any, ...]]:
    return [(f["code"], f["severity"], f["rule"], f.get("offset"), f["region"]) for f in findings]


def lookup_cases() -> List[Tuple[str, str]]:
    """(pack, name) of every lookup case (`<pack>/lookup/<case>.json`), from the directories."""
    return [(pack, p.stem) for pack in PACKS for p in sorted((CORPUS / pack / "lookup").glob("*.json"))]


def lookup_cases_in_manifest() -> List[Tuple[str, str]]:
    found = []
    for key in manifest():
        parts = key.split("/")
        if len(parts) == 3 and parts[1] == "lookup" and parts[0] in PACKS and parts[2].endswith(".json"):
            found.append((parts[0], parts[2][: -len(".json")]))
    return sorted(found)


def port_cases() -> List[Tuple[str, str]]:
    """(pack, name) of every port case (`<pack>/ports/<case>.json`), from the directories."""
    return [(pack, p.stem) for pack in PACKS for p in sorted((CORPUS / pack / "ports").glob("*.json"))]


def port_cases_in_manifest() -> List[Tuple[str, str]]:
    found = []
    for key in manifest():
        parts = key.split("/")
        if len(parts) == 3 and parts[1] == "ports" and parts[0] in PACKS and parts[2].endswith(".json"):
            found.append((parts[0], parts[2][: -len(".json")]))
    return sorted(found)


def api_edit_cases() -> List[Tuple[str, str]]:
    """(pack, name) of every api edit case (`<pack>/api_edits/<case>.json`), from the directories."""
    return [(pack, p.stem) for pack in PACKS for p in sorted((CORPUS / pack / "api_edits").glob("*.json"))]


def api_edit_cases_in_manifest() -> List[Tuple[str, str]]:
    found = []
    for key in manifest():
        parts = key.split("/")
        if len(parts) == 3 and parts[1] == "api_edits" and parts[0] in PACKS and parts[2].endswith(".json"):
            found.append((parts[0], parts[2][: -len(".json")]))
    return sorted(found)
