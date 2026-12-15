"""The driver cases of the corpus through the fake radios and the shell's path (`_testkit._fake`).

Each scenario is a list of recorded sessions. A live write plays them in order; the case's own `expect` says how it ends.
The shell has no rate search and no rate change, so for those three cases the recorded outcome is not reachable: the test
says what the shell does instead, and a new scenario that nobody listed fails.
"""
import hashlib
import json
import pathlib

import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from corpus import (
    CORPUS,
    PACKS,
    driver_scenarios,
    driver_scenarios_in_manifest,
    first_session,
    sessions,
)
from support import validate

fake = _testkit._fake
SCENARIOS = driver_scenarios()
NO_SHELL_PATH = {"rate_change", "rate_search_found", "rate_search_none"}
# the grown reads are read scenarios of the grown mode: a write never runs them
GROWN = {"grown_read", "grown_read_over_max"}
# an identity read has no image: it is checked by its own test below, not as a write or an image read
NO_IMAGE = {"identify"}
SHELL_WRITE = [c for c in SCENARIOS if c[1] not in NO_SHELL_PATH | NO_IMAGE | GROWN]
# the unverified-model scenarios are of generation 2: a read knows the model, not the firmware, so it sends the
# generation 1 ident request; the write tests above run them (the write takes the generation from the image firmware)
GEN2_WRITES = {"unverified_refused", "unverified_allowed", "compat_convert"}
# the operator value refusals (P52) end before any line opens: their transcript has no event, so no read runs
OPERATOR_REFUSED = {"operator_value_missing", "operator_value_out_of_range"}
READS = [c for c in SCENARIOS if c[1] not in NO_SHELL_PATH | NO_IMAGE | GEN2_WRITES | OPERATOR_REFUSED and first_session(*c)["image"]]
IDENTIFY = [c for c in SCENARIOS if c[1] == "identify"]

EXIT = {"ok": 0, "unchanged": 0, "readback-mismatch": 3, "model-mismatch": 4, "firmware-mismatch": 4, "size-mismatch": 4,
        "variant-confirmation-required": 4, "policy-refused": 4, "drift-detected": 4, "model-unverified": 4, "secret-differs": 4,
        "operator-value-missing": 2, "operator-value-invalid": 2, "operator-value-unknown": 2}


def feed(pack, scenario):
    s = sessions(pack, scenario)
    return {"stream": s} if pack == "toyclone" else {"packet": s}


def test_every_listed_scenario_is_collected():
    assert SCENARIOS == driver_scenarios_in_manifest() != []
    assert {p for p, _ in SCENARIOS} == set(PACKS)
    assert {n for _, n in SCENARIOS} >= NO_SHELL_PATH
    for pack, name in SCENARIOS:
        assert sessions(pack, name), (pack, name)


def test_only_the_identity_reads_have_no_image():
    assert {n for p, n in SCENARIOS if not first_session(p, n)["image"]} <= NO_IMAGE | NO_SHELL_PATH | OPERATOR_REFUSED


@pytest.mark.parametrize("case", SHELL_WRITE, ids=lambda c: f"{c[0]}/{c[1]}")
def test_a_live_write_ends_as_the_case_records(case, tmp_path):
    pack, name = case
    meta = first_session(pack, name)
    image = CORPUS / (meta["image"] or meta["write_image"])
    backup = tmp_path / "bk"
    backup.mkdir()
    args = dict(live=True, backup_dir=str(backup), all_blocks=bool(meta.get("all_blocks")),
                confirm_variant=bool(meta.get("confirm_variant")),
                allow_unverified=bool(meta.get("allow_unverified")), clone=bool(meta.get("clone")),
                allow_secret_change=bool(meta.get("allow_secret_change")),
                **feed(pack, name))
    if pack == "toyclone":
        args["port"] = "fake-port"
    if "operator_values" in meta:
        # the operator values of this scenario's write only (P52): ints and decimal strings both work
        args["operator_values"] = dict(meta["operator_values"])
    if "generated" in meta:
        # the caller's host values: the fixed sources' (the transcripts were recorded with them)
        args.update(host_name="fixed-host", adapter_address="02005e000001")
    expect = meta["expect"]
    if expect in ("ok", "unchanged"):
        result, opens, sent = fake.write(str(image), **args)
        assert result["kind"] == ("unchanged" if expect == "unchanged" else "written")
        validate("machine_results.schema.json#/$defs/report", result)
        assert opens >= 1 and sent
        # P52: the written report lists each slot with the value used, nothing for a scenario without values
        if expect == "ok":
            given = meta.get("operator_values", {})
            assert result["operator_values"] == [{"key": k, "value": int(v)} for k, v in sorted(given.items())]
        # P45: how the model difference was settled; the scenario records the pairs it runs
        if "compatibility" in meta:
            assert result["compatibility"] == meta["compatibility"]
        else:
            assert result["compatibility"]["outcome"] == "same-model"
        # P48: the secret guard checked a model with a secret view; the scenario records the view that differed
        guard = result["secret_guard"] if expect == "ok" else None
        if guard is not None:
            secret = meta.get("secret")
            if secret is not None:
                assert guard["checked"] is True
            assert guard["allow_secret_change"] is bool(meta.get("allow_secret_change"))
            want = [{"key": secret["view"], "offset": secret["offset"], "size": secret["size"],
                     "region": secret["region"]}] if secret else []
            assert guard["differing"] == want
        # P44: the chosen set, the write kind and each applied part; empty when no set was chosen
        assert result["preserve"] == meta.get("preserve", {"set": None, "kind": None, "parts": []})
        # P32: a written report lists every declared entry; the scenario records the counts it ends with
        if expect == "ok" and "tolerance" in meta:
            assert result["readback_tolerance"] == meta["tolerance"]
        # P33: one entry per declaration with the recorded counts, never a host value
        if expect == "ok" and "generated" in meta:
            assert result["generated"] == meta["generated"]
            assert "fixed-host" not in str(result)
        elif expect == "ok":
            assert result["generated"] == []
        # P49: the exact payload and the plan are stored next to the backup, and the report names both with their digests
        stored = result["stored_payload"]
        payload = pathlib.Path(stored["payload"]).read_bytes()
        plan = pathlib.Path(stored["plan"]).read_bytes()
        assert hashlib.sha256(payload).hexdigest() == stored["sha256"] and len(payload) == stored["size"]
        assert hashlib.sha256(plan).hexdigest() == stored["plan_sha256"]
        assert json.loads(plan)["payload"]["sha256"] == stored["sha256"]
        assert pathlib.Path(stored["payload"]).parent == backup == pathlib.Path(stored["plan"]).parent
        if "payload_sha256" in meta:
            assert stored["sha256"] == meta["payload_sha256"]
        # the backup is read before the first write frame
        paths = [p for p, _ in sent]
        if "write" in paths:
            assert paths.index("read") < paths.index("write")
        assert list(backup.iterdir())
        return
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), **args)
    assert e.value.code == expect
    assert e.value.exit_code == EXIT.get(expect, 1)
    if expect.startswith("operator-value-"):
        # refused before any line opens: nothing opened and nothing saved
        assert e.value.opens == 0 and not list(backup.iterdir())
        return
    assert e.value.opens >= 1
    if expect == "secret-differs":
        # refused before the backup is saved and before any write-path frame: only the backup session opened
        assert e.value.opens == 1 and not list(backup.iterdir())
        secret = meta["secret"]
        assert f"secret view {secret['view']}" in str(e.value) and secret["region"] in str(e.value)
    if expect == "drift-detected":
        # a refusal before the write session: the backup is stored, no frame went out on the write path
        assert [p.name for p in backup.iterdir()]
        assert f"offset {meta['drift_at']} " in str(e.value)


@pytest.mark.parametrize("case", READS, ids=lambda c: f"{c[0]}/{c[1]}")
def test_a_read_of_the_first_session(case, tmp_path):
    pack, name = case
    meta = first_session(pack, name)
    image = (CORPUS / meta["image"]).read_bytes()
    model = rk.detect(image)["model"]
    args = dict(model=model, out=str(tmp_path / "image"), backup_dir=str(tmp_path / "bk"), **feed(pack, name))
    if meta.get("mode"):
        args["mode"] = meta["mode"]
    if pack == "toyclone":
        args["port"] = "fake-port"
    try:
        result, opens, sent = fake.read(pack, **args)
    except rk.DriverError as e:
        # a refusal of the identity, or a machine that did not finish: the code is the one of the case
        assert e.code in {"model-mismatch", "size-mismatch", "firmware-mismatch", "machine-failed"}, e
        assert e.exit_code in (1, 4)
        return
    validate("machine_results.schema.json#/$defs/read", result)
    assert result["kind"] == "read" and (tmp_path / "image").exists()
    assert {p for p, _ in sent} == {"read"}


def test_both_packs_have_an_identify_scenario():
    assert {p for p, _ in IDENTIFY} == set(PACKS)


@pytest.mark.parametrize("case", IDENTIFY, ids=lambda c: c[0])
def test_identify_returns_the_recorded_identity(case, tmp_path):
    pack, name = case
    args = feed(pack, name)
    if pack == "toyclone":
        args["port"] = "fake-port"
    result, opens, sent = fake.identify(pack, **args)
    validate("machine_results.schema.json#/$defs/identify", result)
    assert result["kind"] == "identify"
    assert result["identity"] == first_session(pack, name)["identity"]
    assert opens == 1
    assert sent and {p for p, _ in sent} == {"read"}
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize("name", sorted(NO_SHELL_PATH))
def test_the_shell_does_not_search_or_change_a_rate(name, tmp_path):
    with pytest.raises(rk.RigpackError) as e:
        fake.read(
            "toyclone",
            model="TC1A",
            port="fake-port",
            out=str(tmp_path / "image"),
            backup_dir=str(tmp_path / "bk"),
            **feed("toyclone", name),
        )
    assert e.value.exit_code == 1
    assert e.value.opens == 1


def variant_write(tmp_path, scenario, **extra):
    meta = first_session("toyclone", scenario)
    backup = tmp_path / "bk"
    backup.mkdir()
    args = dict(live=True, backup_dir=str(backup), port="fake-port", **feed("toyclone", scenario), **extra)
    return CORPUS / meta["image"], args, backup


def test_the_variant_scenario_is_refused_without_the_confirmation(tmp_path):
    image, args, backup = variant_write(tmp_path, "variant_unconfirmed")
    for extra in ({}, {"confirm_variant": False}):
        with pytest.raises(rk.DriverError) as e:
            fake.write(str(image), **args, **extra)
        assert e.value.code == "variant-confirmation-required"
        assert e.value.exit_code == 4
        assert "TC1A" in str(e.value) and "TC1D" in str(e.value)
        assert not list(backup.iterdir())


def test_the_confirmed_variant_scenario_passes_step_5_saves_the_backup_and_ends_with_policy_refused(tmp_path):
    image, args, backup = variant_write(tmp_path, "variant_unconfirmed", confirm_variant=True)
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), **args)
    assert e.value.code == "policy-refused"
    assert len(list(backup.iterdir())) == 2


def payload_args(tmp_path, name, backup):
    meta = first_session("toyclone", name)
    return CORPUS / meta["image"], dict(live=True, backup_dir=str(backup), port="fake-port", **feed("toyclone", name))


def test_a_second_write_leaves_the_files_of_the_first_and_adds_its_own(tmp_path):
    backup = tmp_path / "bk"
    backup.mkdir()
    first_image, first_args = payload_args(tmp_path, "payload_stored", backup)
    first, _, _ = fake.write(str(first_image), **first_args)
    kept = {p.name: p.read_bytes() for p in backup.iterdir()}
    second_image, second_args = payload_args(tmp_path, "payload_second", backup)
    second, _, _ = fake.write(str(second_image), **second_args)
    a, b = first["stored_payload"], second["stored_payload"]
    assert a["sha256"] != b["sha256"] and a["payload"] != b["payload"] and a["plan"] != b["plan"]
    for name, data in kept.items():
        assert (backup / name).read_bytes() == data
    assert len(list(backup.iterdir())) == 2 * len(kept)


def test_a_planted_different_payload_file_is_refused_before_the_write_session(tmp_path):
    probe = tmp_path / "probe"
    probe.mkdir()
    image, args = payload_args(tmp_path, "payload_stored", probe)
    done, _, _ = fake.write(str(image), **args)
    backup = tmp_path / "bk"
    backup.mkdir()
    planted = backup / pathlib.Path(done["stored_payload"]["payload"]).name
    planted.write_bytes(b"other")
    image, args = payload_args(tmp_path, "payload_stored", backup)
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), **args)
    assert e.value.code == "payload-exists-different" and str(planted) in str(e.value)
    assert e.value.opens == 1 and planted.read_bytes() == b"other"


def test_the_dry_run_reports_the_variants_and_the_confirmation(tmp_path):
    image, args, _ = variant_write(tmp_path, "variant_unconfirmed")
    for confirmed in (False, True):
        result, opens, sent = fake.write(str(image), port="fake-port", confirm_variant=confirmed, **feed("toyclone", "variant_unconfirmed"))
        assert result["kind"] == "dry-run" and opens == 0 and not sent
        assert result["variants"] == [{"model": "TC1D", "fields": ["output_stage", "front_panel"]}]
        assert result["variant_confirmed"] is confirmed
        validate("machine_results.schema.json#/$defs/dry_run", result)


@pytest.mark.parametrize("extra", [
    {"adapter_address": "02005e000001"},
    {"host_name": "fixed-host"},
    {"host_name": "a-host-name-that-is-too-long", "adapter_address": "02005e000001"},
    {"host_name": "fixed-host", "adapter_address": "02005e0000"},
    {"host_name": "bad\x7fhost", "adapter_address": "02005e000001"},
])
def test_a_live_write_without_a_fitting_host_value_is_refused_before_any_line_opens(extra, tmp_path):
    meta = first_session("toypacket", "generated_write")
    backup = tmp_path / "bk"
    backup.mkdir()
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(CORPUS / meta["image"]), live=True, backup_dir=str(backup), **extra,
                   **feed("toypacket", "generated_write"))
    assert e.value.code == "generated-source-missing"
    assert e.value.exit_code == 2
    assert e.value.opens == 0
    assert not list(backup.iterdir())
    assert "fixed-host" not in str(e.value)


# ---- the expected plan of a write (ADR 0044 S2): plan-differs before any line opens


@pytest.mark.parametrize("pack", sorted(PACKS))
def test_a_live_write_takes_the_digest_of_its_dry_run_and_refuses_another(pack, tmp_path):
    meta = first_session(pack, "success")
    image = str(CORPUS / meta["image"])
    backup = tmp_path / "bk"
    backup.mkdir()
    port = {"port": "fake-port"} if pack == "toyclone" else {}
    args = dict(live=True, backup_dir=str(backup), all_blocks=bool(meta.get("all_blocks")), **port,
                **feed(pack, "success"))
    plan, _, _ = fake.write(image, all_blocks=bool(meta.get("all_blocks")), **port, **feed(pack, "success"))
    validate("machine_results.schema.json#/$defs/dry_run", plan)
    with pytest.raises(rk.DriverError) as e:
        fake.write(image, expected_plan="0" * 64, **args)
    assert e.value.code == "plan-differs" and plan["plan_digest"] in str(e.value)
    assert e.value.opens == 0 and e.value.sent == [] and not list(backup.iterdir())
    result, _, sent = fake.write(image, expected_plan=plan["plan_digest"], **args)
    assert result["kind"] == "written" and sent


# ---- the restore run (schema 0.3.17, P31, F25): the generated scenarios of conformance/toyclone/restore/

RESTORE = CORPUS / "toyclone" / "restore"
ITEMS = {"backlight": "high", "squelch": 4}


def restore_sessions(scenario):
    return [str(p) for p in sorted((RESTORE / scenario).glob("[0-9]*.json"))]


def test_a_dry_run_restore_returns_the_three_step_plan_and_opens_nothing():
    plan, opens, sent = fake.restore(str(RESTORE / "inputs" / "container_radio_read.tcx"), items=ITEMS)
    assert plan["kind"] == "restore-dry-run"
    assert [s["step"] for s in plan["steps"]] == ["write", "restart", "live-set"]
    assert (opens, sent) == (0, [])


def test_a_live_restore_on_the_fake_succeeds_and_sets_the_items_in_the_declared_order(tmp_path):
    result, opens, sent = fake.restore(
        str(RESTORE / "inputs" / "container_radio_read.tcx"), port="p", items=ITEMS, live=True,
        backup_dir=str(tmp_path), allow_unverified=True, stream=restore_sessions("full"))
    assert result["kind"] == "restore" and opens > 0
    assert [s["step"] for s in result["steps"]] == ["write", "restart", "live-set"]
    frames = [bytes.fromhex(f[1]) for f in sent]
    sets = [f for f in frames if f.startswith((b"SQL ", b"BL "))]
    assert sets == [b"SQL 4\r", b"SQL 2\r", b"BL 2\r"]
    assert result["events"] == []


@pytest.mark.parametrize("live", [False, True])
def test_a_restore_of_the_new_file_container_raises_backup_not_radio_read_before_any_line(live, tmp_path):
    extra = {"port": "p", "live": True, "backup_dir": str(tmp_path)} if live else {}
    with pytest.raises(rk.DriverError) as e:
        fake.restore(str(RESTORE / "inputs" / "container_new_file.tcx"), items=ITEMS, **extra)
    assert e.value.code == "backup-not-radio-read" and e.value.exit_code == 4
    assert e.value.opens == 0 and e.value.sent == []


def test_a_live_restore_of_an_unverified_model_raises_model_unverified_without_the_keyword(tmp_path):
    with pytest.raises(rk.DriverError) as e:
        fake.restore(
            str(RESTORE / "inputs" / "container_radio_read.tcx"), port="p", items=ITEMS, live=True,
            backup_dir=str(tmp_path), stream=restore_sessions("unverified_refused"))
    assert e.value.code == "model-unverified" and e.value.exit_code == 4
    assert "TC1F" in str(e.value) and "unverified" in str(e.value)
    # the backup read opened a line, and no frame went out on the write path
    assert e.value.opens >= 1 and all(p == "read" for p, _ in e.value.sent)


@pytest.mark.parametrize("live", [False, True])
def test_a_restore_with_an_undeclared_operator_value_raises_unknown_before_any_line(live, tmp_path):
    extra = {"port": "p", "live": True, "backup_dir": str(tmp_path)} if live else {}
    with pytest.raises(rk.DriverError) as e:
        fake.restore(
            str(RESTORE / "inputs" / "container_radio_read.tcx"), items=ITEMS,
            operator_values={"nope": 1}, allow_unverified=True, **extra)
    assert e.value.code == "operator-value-unknown" and e.value.exit_code == 2
    assert e.value.opens == 0 and e.value.sent == []


def test_a_dry_run_write_of_an_unverified_model_reports_the_status_and_the_flag():
    image = CORPUS / "toyclone" / "restore" / "inputs" / "image_f_edit.tcimg"
    for flag in (False, True):
        plan, opens, sent = fake.write(str(image), allow_unverified=flag)
        assert plan["model_status"] == "unverified" and plan["allow_unverified"] is flag
        validate("machine_results.schema.json#/$defs/dry_run", plan)
        assert (opens, sent) == (0, [])
        assert any("allow-unverified" in m for m in plan["missing"]) is (not flag)


# ---- the model compatibility pairs (schema 0.3.25, P45): the scenarios compat_refused, compat_as_is, compat_convert


def compat_args(tmp_path, scenario, **extra):
    meta = first_session("toyclone", scenario)
    backup = tmp_path / "bk"
    backup.mkdir()
    args = dict(live=True, backup_dir=str(backup), port="fake-port", **feed("toyclone", scenario), **extra)
    return CORPUS / meta["image"], args, backup


def test_an_undeclared_pair_raises_model_mismatch_naming_both_models_and_saves_no_backup(tmp_path):
    image, args, backup = compat_args(tmp_path, "compat_refused")
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), **args)
    assert e.value.code == "model-mismatch" and e.value.exit_code == 4
    assert "TC1A" in str(e.value) and "TC1F" in str(e.value)
    assert e.value.opens == 1 and not list(backup.iterdir())
    assert all(p == "read" for p, _ in e.value.sent)


def test_a_convert_pair_writes_and_the_report_and_the_dry_run_name_the_rule(tmp_path):
    image, args, backup = compat_args(tmp_path, "compat_convert", allow_unverified=True)
    result, opens, sent = fake.write(str(image), **args)
    assert result["kind"] == "written"
    assert result["compatibility"] == {"image_model": "TC1F", "radio_model": "TC1A", "outcome": "convert",
                                       "conversion": "image_scaled"}
    validate("machine_results.schema.json#/$defs/report", result)
    assert "write" in [p for p, _ in sent] and list(backup.iterdir())
    plan, opens, sent = fake.write(str(image), port="fake-port", allow_unverified=True,
                                   **feed("toyclone", "compat_convert"))
    assert plan["kind"] == "dry-run" and opens == 0 and not sent
    assert plan["compatibility"] == [{"radio": "TC1A", "outcome": "convert", "conversion": "image_scaled"}]
    validate("machine_results.schema.json#/$defs/dry_run", plan)


def test_a_write_as_is_pair_reports_write_as_is(tmp_path):
    image, args, _ = compat_args(tmp_path, "compat_as_is")
    result, _, _ = fake.write(str(image), **args)
    assert result["compatibility"] == {"image_model": "TC1E", "radio_model": "TC1A", "outcome": "write-as-is",
                                       "conversion": None}


# ---- the radio-owned parts (schema 0.3.26, P44): the scenarios preserve_merge, preserve_clone, preserve_readback_mismatch


def test_a_clone_write_names_the_kind_and_the_clone_parts_and_a_plain_write_does_not(tmp_path):
    for name, clone in (("preserve_merge", False), ("preserve_clone", True)):
        meta = first_session("toyclone", name)
        backup = tmp_path / name
        backup.mkdir()
        result, _, sent = fake.write(str(CORPUS / meta["image"]), live=True, backup_dir=str(backup), port="fake-port",
                                     clone=clone, **feed("toyclone", name))
        assert result["preserve"] == meta["preserve"]
        assert result["preserve"]["kind"] == ("clone" if clone else None)
        assert [p["id"] for p in result["preserve"]["parts"]][-1] == ("clone_second_channel" if clone else
                                                                      "marked_first_channel")
        validate("machine_results.schema.json#/$defs/report", result)
        assert "write" in [p for p, _ in sent]


def test_a_dry_run_lists_the_declared_sets_and_the_clone_parts_only_with_the_option():
    meta = first_session("toyclone", "preserve_merge")
    image = CORPUS / meta["image"]
    for clone in (False, True):
        plan, opens, sent = fake.write(str(image), port="fake-port", clone=clone, **feed("toyclone", "preserve_merge"))
        assert opens == 0 and not sent
        assert plan["preserve"]["sets"][0]["id"] == "marked"
        assert plan["preserve"]["sets"][0]["markers"] == [{"source": "radio", "field": "tc.header.build",
                                                          "value": "3905"}]
        assert plan["preserve"]["kind"] == ("clone" if clone else None)
        assert (plan["preserve"]["kind_parts"] is not None) is clone
        validate("machine_results.schema.json#/$defs/dry_run", plan)


def test_the_read_back_of_an_unmerged_radio_raises_readback_mismatch(tmp_path):
    image, args, _ = compat_args(tmp_path, "preserve_readback_mismatch")
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), **args)
    assert e.value.code == "readback-mismatch" and e.value.exit_code == 3


def test_operator_values_take_ints_and_decimal_strings_and_nothing_else(tmp_path):
    pack, name = "toypacket", "operator_value_write"
    meta = first_session(pack, name)
    base = dict(live=True, backup_dir=str(tmp_path / "b"), **feed(pack, name))
    (tmp_path / "b").mkdir()
    result, _, _ = fake.write(str(CORPUS / meta["image"]), operator_values={"tp_unit_id": 1234}, **base)
    assert result["operator_values"] == [{"key": "tp_unit_id", "value": 1234}]
    for bad in ({"tp_unit_id": True}, {"tp_unit_id": 1.5}, {"tp_unit_id": -1}, {1: 2}):
        with pytest.raises(TypeError):
            fake.write(str(CORPUS / meta["image"]), operator_values=bad, **base)


def test_a_second_write_does_not_inherit_the_operator_value_of_the_first(tmp_path):
    pack = "toypacket"
    meta = first_session(pack, "operator_value_write")
    (tmp_path / "b").mkdir()
    base = dict(live=True, backup_dir=str(tmp_path / "b"))
    fake.write(str(CORPUS / meta["image"]), operator_values={"tp_unit_id": "1234"},
               **base, **feed(pack, "operator_value_write"))
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(CORPUS / meta["image"]), **base, **feed(pack, "operator_value_missing"))
    assert e.value.code == "operator-value-missing" and e.value.opens == 0


# ---- the restore run over packets: the generated scenarios of conformance/toypacket/restore/

PACKET_RESTORE = CORPUS / "toypacket" / "restore"
PACKET_ITEMS = {"gain": 12, "tone": 5}


def packet_sessions(scenario):
    return [str(p) for p in sorted((PACKET_RESTORE / scenario).glob("[0-9]*.json"))]


def test_a_dry_run_packet_restore_needs_no_port_and_opens_nothing():
    plan, opens, sent = fake.restore(
        str(PACKET_RESTORE / "inputs" / "radio_edit.tpimg"), radio="toypacket", items=PACKET_ITEMS)
    assert plan["kind"] == "restore-dry-run"
    assert [s["step"] for s in plan["steps"]] == ["write", "restart", "live-set"]
    assert (opens, sent) == (0, [])


def test_a_live_packet_restore_on_the_fake_returns_the_done_result(tmp_path):
    result, opens, sent = fake.restore(
        str(PACKET_RESTORE / "inputs" / "radio_edit.tpimg"), radio="toypacket", items=PACKET_ITEMS, live=True,
        backup_dir=str(tmp_path), packet=packet_sessions("full"))
    assert result["kind"] == "restore"
    assert result["steps"][1]["probes"] == 3
    assert opens == len(packet_sessions("full")) and sent


@pytest.mark.parametrize("scenario, file, code, step", [
    ("restart_timeout", "radio_edit.tpimg", "restore-restart-timeout", "restart"),
    ("undeclared_model", "radio_edit_tp1b.tpimg", "restore-not-declared", None),
])
def test_a_refused_or_failed_packet_restore_raises_with_the_code(scenario, file, code, step, tmp_path):
    with pytest.raises(rk.DriverError) as e:
        fake.restore(
            str(PACKET_RESTORE / "inputs" / file), radio="toypacket", items=PACKET_ITEMS, live=True,
            backup_dir=str(tmp_path), packet=packet_sessions(scenario))
    assert e.value.code == code
    assert getattr(e.value, "step", None) == step
