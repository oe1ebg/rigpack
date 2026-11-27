"""The four lookup functions of the dictionary (ADR 0031): a result of each and the `request` error."""
import pytest

import rigpack_testkit as pkg

IDENT = "54433f0d0a"  # a frame that the made-up toyclone read gate admits
DENIED = "585820370d"  # a frame that a deny entry of the toyclone pack refuses


def test_dict_lookup_gives_count_and_entries():
    r = pkg.dict_lookup("rd_ident")
    assert r["count"] >= 1
    first = r["entries"][0]
    assert first["dictionary"] == "toyclone/protocol"
    assert first["section"] == "read_allowlist"
    assert first["entry"]["id"] == "rd_ident"
    assert pkg.dict_lookup("RD_IDENT")["count"] == r["count"]
    assert pkg.dict_lookup("no-such-key-anywhere") == {"count": 0, "entries": []}


def test_dict_lookup_limit_and_pack_filter():
    full = pkg.dict_lookup("structure")
    assert full["count"] >= 2
    assert len(pkg.dict_lookup("structure", limit=0)["entries"]) == 1
    assert pkg.dict_lookup("structure", limit=1)["count"] == full["count"]
    only = pkg.dict_lookup("structure", pack="toypacket")
    assert {e["dictionary"].split("/")[0] for e in only["entries"]} == {"toypacket"}


def test_dict_search_needs_every_word():
    r = pkg.dict_search("ident")
    assert r["total"] >= 1 and r["shown"] == len(r["hits"])
    assert set(r["hits"][0]) == {"dictionary", "section", "key", "doc"}
    narrower = pkg.dict_search("ident zzzzzzzz")
    assert narrower == {"total": 0, "shown": 0, "hits": []}
    assert len(pkg.dict_search("ident", limit=1)["hits"]) == 1


def test_spec_version_lists_the_kit_the_schemas_and_the_packs():
    v = pkg.spec_version()
    assert v["kit_version"] == pkg.__version__
    assert [p["id"] for p in v["packs"]] == ["toyclone", "toypacket"]
    assert "binding_api.schema.json" in v["schemas"]
    # the dictionary may be one patch ahead of its schema (same minor)
    assert v["binding_api_version"].rsplit(".", 1)[0] == v["schemas"]["binding_api.schema.json"].rsplit(".", 1)[0]


def test_command_describe_of_a_protocol_key_and_of_hex_frames():
    d = pkg.command_describe("toyclone", "ident_line")
    assert d["pack"] == "toyclone" and d["code"] == "ident_line"
    assert d["command"]["key"] == "ident_line"
    assert "read_path" not in d
    ok = pkg.command_describe("toyclone", IDENT)
    assert ok["read_path"]["verdict"] == "admitted"
    assert ok["read_path"]["rule"] == "rd_ident"
    no = pkg.command_describe("toyclone", DENIED)
    assert no["write_path"]["reason"] == "deny"


@pytest.mark.parametrize(
    "call",
    [
        lambda: pkg.dict_lookup("x", pack="nope"),
        lambda: pkg.dict_lookup("  "),
        lambda: pkg.dict_search("x", pack="nope"),
        lambda: pkg.dict_search(" "),
        lambda: pkg.command_describe("nope", IDENT),
        lambda: pkg.command_describe("toyclone", "not-a-key"),
        lambda: pkg.command_describe("toyclone", ""),
    ],
)
def test_a_bad_request_is_a_request_error(call):
    with pytest.raises(pkg.RequestError):
        call()
