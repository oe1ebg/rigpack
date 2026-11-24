"""What the unit and the integration tier share: the repository root, the kit schemas, inputs made in memory.

The inputs are made by the repository's own fixture generators (`tools/make_fixtures*.py`), in memory: nothing is read
from the fixture directory of the repository here (the unit tier is data-free, SPEC R16).
"""
from __future__ import annotations

import copy
import json
import pathlib
import re
import sys
from typing import Any, Dict, Optional

from jsonschema import Draft202012Validator
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012

ROOT = pathlib.Path(__file__).resolve().parents[4]
SCHEMAS = ROOT / "spec" / "schema"
DICTIONARY = ROOT / "spec" / "dictionary" / "binding_api.json"
SCHEMA_BASE = "https://rigpack.invalid/spec/schema/"

if str(ROOT / "tools") not in sys.path:
    sys.path.insert(0, str(ROOT / "tools"))

import make_fixtures as mf  # noqa: E402
import make_fixtures_toypacket as mp  # noqa: E402


def dictionary() -> Dict[str, Any]:
    return json.loads(DICTIONARY.read_text(encoding="utf-8"))


def workspace_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    section = text.split("[workspace.package]", 1)[1]
    m = re.search(r'^version\s*=\s*"([^"]+)"', section, re.M)
    assert m, "no workspace version"
    return m.group(1)


_REGISTRY: Optional[Registry] = None


def _registry() -> Registry:
    global _REGISTRY
    if _REGISTRY is None:
        resources = []
        for p in sorted(SCHEMAS.glob("*.schema.json")):
            doc = json.loads(p.read_text(encoding="utf-8"))
            resources.append((doc["$id"], Resource.from_contents(doc, DRAFT202012)))
        _REGISTRY = Registry().with_resources(resources)
    return _REGISTRY


def validate(ref: str, value: Any) -> None:
    """Validate `value` against `file.schema.json` or `file.schema.json#/$defs/name` of the kit."""
    Draft202012Validator({"$ref": SCHEMA_BASE + ref}, registry=_registry()).validate(value)


def with_hex_data(built: Dict[str, Any]) -> Dict[str, Any]:
    """A build result as its schema has it: the file under `data` as lowercase hex."""
    out = dict(built)
    out["data"] = built["data"].hex()
    return out


def without_data(built: Dict[str, Any]) -> Dict[str, Any]:
    out = dict(built)
    out.pop("data")
    return out


def check_regions(rows: Any) -> None:
    """`regions` returns a list of the dictionary's `RegionInfo` shape."""
    shape = dictionary()["shapes"]["RegionInfo"]["keys"]
    assert isinstance(rows, list) and rows
    for row in rows:
        assert set(row) == set(shape), row


def toyclone_image(name: str = "image_a_basic") -> bytes:
    return mf.image_bytes(mf.fixture_images()[name])


def toyclone_container() -> bytes:
    return mf.container_bytes(mf.fixture_images()["image_a_basic"], 1, "TCW 2.1.0", mf.blob_pattern(mf.BLOB))


def toypacket_image(name: str = "image_a_basic") -> bytes:
    return mp.image_bytes(mp.fixture_images()[name])


def toypacket_container() -> bytes:
    return mp.container_bytes(mp.image_bytes(mp.fixture_images()["image_a_basic"]), 1)


def everything() -> Dict[str, bytes]:
    """One file of every format of the two packs."""
    return {
        "toyclone image": toyclone_image(),
        "toyclone container": toyclone_container(),
        "toypacket image": toypacket_image(),
        "toypacket container": toypacket_container(),
    }


def mutated(data: bytes, offset: int) -> bytes:
    out = bytearray(data)
    out[offset] ^= 0xFF
    return bytes(out)


def deep(value: Any) -> Any:
    return copy.deepcopy(value)


def unredacted(value: Any, fill: Any = 1234) -> Any:
    """A document with every redacted secret marker replaced by `fill`: a document that builds without secrets."""
    if isinstance(value, dict):
        if value == {"redacted": True}:
            return fill
        return {k: unredacted(v, fill) for k, v in value.items()}
    if isinstance(value, list):
        return [unredacted(v, fill) for v in value]
    return value
