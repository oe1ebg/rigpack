"""Unit tier: the house rules of the requirements (OpenSpec, ADR 0051), data-free, no Node, no network.

`check_requirements` reads `openspec/specs/*/spec.md` and returns the problems as text. The first tests feed it small damaged
samples and assert that each rule bites. The last tests check the tooling around it: the pinned CLI, the recipes, the skills
and `openspec/config.yaml`. The real folder passes while it holds no capability.
"""
import json
import pathlib
import re

import pytest
import yaml

ROOT = pathlib.Path(__file__).resolve().parents[2]
TIERED = {8, 9, 10, 12, 13, 14}  # the capabilities whose tests span the unit and the integration tier

TITLE = re.compile(r"^R(\d+)\.(\d+) \S")
HEADING = re.compile(r"^(#{1,4}) (.*)$", re.MULTILINE)


def requirement_blocks(text):
    """(title, body) per `### Requirement:` heading; the body ends at the next heading of level 1 to 3."""
    blocks = []
    parts = re.split(r"^### Requirement: ?(.*)$", text, flags=re.MULTILINE)
    for i in range(1, len(parts), 2):
        body = re.split(r"^#{1,3} ", parts[i + 1], maxsplit=1, flags=re.MULTILINE)[0]
        blocks.append((parts[i].strip(), body))
    return blocks


def check_capability(folder, root):
    """The problems of one capability folder, and (its R number or None, the Tests paths of its requirements)."""
    problems, paths, numbers = [], [], set()
    name = folder.name
    spec = folder / "spec.md"
    if not spec.is_file():
        return [f"{name}: no spec.md"], None, paths
    if [p for p in folder.rglob("spec.md") if p != spec]:
        problems.append(f"{name}: more than one spec.md")
    text = spec.read_text(encoding="utf-8")
    purpose = re.search(r"^## Purpose\s*\n(.*?)(?=^## |\Z)", text, flags=re.MULTILINE | re.DOTALL)
    if not purpose or len(purpose.group(1).strip()) < 50:
        problems.append(f"{name}: needs a ## Purpose of 50 characters or more")
    blocks = requirement_blocks(text)
    if not blocks:
        problems.append(f"{name}: no requirement")
    for title, body in blocks:
        where = f"{name}: {title}"
        match = TITLE.match(title)
        if match:
            numbers.add(int(match.group(1)))
        else:
            problems.append(f"{where}: the title must start with R<n>.<m> and a name")
        head = body.partition("#### Scenario:")[0]
        if not re.search(r"\bSHALL\b", head):
            problems.append(f"{where}: the requirement text needs SHALL")
        scenario_texts = ["#### Scenario:" + s for s in re.split(r"#### Scenario:", body)[1:]]
        if not any(re.search(r"^\s*- \*\*WHEN\*\*", s, re.M) and re.search(r"^\s*- \*\*THEN\*\*", s, re.M) for s in scenario_texts):
            problems.append(f"{where}: needs a #### Scenario: with a **WHEN** and a **THEN** line")
        tests = [line.strip() for line in head.splitlines() if line.strip().startswith("Tests:")]
        if len(tests) != 1:
            problems.append(f"{where}: needs exactly one Tests: line, found {len(tests)}")
            continue
        if [line for line in head.splitlines() if line.strip()][-1].strip() != tests[0]:
            problems.append(f"{where}: the Tests: line must be the last line of the requirement text")
        value = tests[0][len("Tests:"):].strip()
        if value == "no test":
            continue
        for path in (p.strip().strip("`") for p in value.split(",")):
            if not path or not (root / path).exists():
                problems.append(f"{where}: Tests: names {path!r}, which does not exist")
            else:
                paths.append(path)
    if len(numbers) > 1:
        problems.append(f"{name}: the requirements carry more than one R number: {sorted(numbers)}")
    number = next(iter(numbers)) if len(numbers) == 1 else None
    if number in TIERED:
        if not any("tests/integration" in p for p in paths):
            problems.append(f"{name}: R{number} needs a test path with tests/integration")
        if not any("tests/integration" not in p for p in paths):
            problems.append(f"{name}: R{number} needs a test path outside tests/integration (the unit tier)")
    return problems, number, paths


def check_requirements(specs, root):
    """All problems of the folder `specs` (openspec/specs). Paths of Tests: lines are relative to `root`."""
    problems, owner, seen = [], {}, {}
    for folder in sorted(p for p in pathlib.Path(specs).iterdir() if p.is_dir()):
        found, number, _ = check_capability(folder, root)
        problems += found
        if number is not None:
            if number in owner:
                problems.append(f"{folder.name}: R{number} is also used by {owner[number]}")
            owner[number] = folder.name
        spec = folder / "spec.md"
        if spec.is_file():
            for title, _ in requirement_blocks(spec.read_text(encoding="utf-8")):
                match = TITLE.match(title)
                if match:
                    rule = match.group(0).split(" ")[0]
                    if rule in seen:
                        problems.append(f"{folder.name}: the ID {rule} is also used in {seen[rule]}")
                    seen[rule] = folder.name
    return problems


# ---- samples

GOOD = """# {name} Specification

## Purpose
A capability that exists to prove that the checker accepts a well-formed file of requirements.

## Requirements

### Requirement: R{n}.1 First rule
The kit SHALL do the first thing.

Tests: {tests}

#### Scenario: The first thing is done
- **WHEN** the toyclone pack is loaded
- **THEN** the first thing is done

### Requirement: R{n}.2 Second rule
The kit SHALL NOT do the second thing.

Tests: no test

#### Scenario: The second thing is refused
- **WHEN** the toypacket pack asks for it
- **THEN** the kit refuses
"""


@pytest.fixture
def tree(tmp_path):
    """A root with two test files and an empty specs folder."""
    for path in ("crates/a/src/lib.rs", "crates/a/tests/integration/t.rs", "tools/tests/test_x.py"):
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / path).write_text("x\n", encoding="utf-8")
    (tmp_path / "specs").mkdir()
    return tmp_path


def put(tree, name, text=None, n=1, tests="crates/a/src/lib.rs"):
    folder = tree / "specs" / name
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "spec.md").write_text(text if text is not None else GOOD.format(name=name, n=n, tests=tests), encoding="utf-8")
    return folder / "spec.md"


def problems(tree):
    return check_requirements(tree / "specs", tree)


def edit(spec, old, new):
    text = spec.read_text(encoding="utf-8")
    assert old in text
    spec.write_text(text.replace(old, new, 1), encoding="utf-8")


def test_a_good_capability_passes_and_the_gitkeep_is_not_a_capability(tree):
    put(tree, "alpha", n=1)
    put(tree, "beta", n=2, tests="crates/a/src/lib.rs, tools/tests/test_x.py")
    (tree / "specs" / ".gitkeep").write_text("", encoding="utf-8")
    assert problems(tree) == []


def test_the_real_requirements_pass():
    specs = ROOT / "openspec" / "specs"
    assert specs.is_dir()
    assert check_requirements(specs, ROOT) == []


def test_a_folder_without_spec_md_is_reported(tree):
    (tree / "specs" / "empty").mkdir()
    assert problems(tree) == ["empty: no spec.md"]


def test_a_second_spec_md_in_a_capability_is_reported(tree):
    put(tree, "alpha")
    (tree / "specs" / "alpha" / "more").mkdir()
    (tree / "specs" / "alpha" / "more" / "spec.md").write_text("x\n", encoding="utf-8")
    assert any("more than one spec.md" in p for p in problems(tree))


@pytest.mark.parametrize("purpose", ["", "Too short."])
def test_a_purpose_under_fifty_characters_is_reported(tree, purpose):
    spec = put(tree, "alpha")
    edit(spec, "A capability that exists to prove that the checker accepts a well-formed file of requirements.", purpose)
    assert any("## Purpose" in p for p in problems(tree))


def test_a_missing_purpose_heading_is_reported(tree):
    spec = put(tree, "alpha")
    edit(spec, "## Purpose", "## Why")
    assert any("## Purpose" in p for p in problems(tree))


@pytest.mark.parametrize("title", ["First rule", "R1 First rule", "R1.1", "r1.1 First rule"])
def test_a_title_that_does_not_start_with_an_id_is_reported(tree, title):
    spec = put(tree, "alpha")
    edit(spec, "R1.1 First rule", title)
    assert any("title must start with R<n>.<m>" in p for p in problems(tree))


def test_an_id_used_twice_is_reported_within_and_across_capabilities(tree):
    spec = put(tree, "alpha")
    edit(spec, "R1.2 Second rule", "R1.1 Second rule")
    assert any("the ID R1.1 is also used" in p for p in problems(tree))
    put(tree, "beta", n=1)
    assert any("R1 is also used by alpha" in p for p in problems(tree))


def test_two_numbers_in_one_capability_are_reported(tree):
    spec = put(tree, "alpha")
    edit(spec, "R1.2 Second rule", "R2.1 Second rule")
    assert any("more than one R number" in p for p in problems(tree))


def test_a_requirement_without_shall_is_reported(tree):
    spec = put(tree, "alpha")
    edit(spec, "The kit SHALL do the first thing.", "The kit does the first thing.")
    assert any("R1.1 First rule: the requirement text needs SHALL" in p for p in problems(tree))


def test_a_shall_in_a_scenario_does_not_count(tree):
    spec = put(tree, "alpha")
    edit(spec, "The kit SHALL do the first thing.", "The kit does the first thing.")
    edit(spec, "- **THEN** the first thing is done", "- **THEN** the kit SHALL be done")
    assert any("needs SHALL" in p for p in problems(tree))


@pytest.mark.parametrize("old, new", [
    ("#### Scenario: The first thing is done\n- **WHEN** the toyclone pack is loaded\n- **THEN** the first thing is done\n", ""),
    ("- **WHEN** the toyclone pack is loaded\n", ""),
    ("- **THEN** the first thing is done", "- the first thing is done"),
])
def test_a_requirement_without_a_scenario_with_when_and_then_is_reported(tree, old, new):
    spec = put(tree, "alpha")
    edit(spec, old, new)
    assert any("R1.1 First rule: needs a #### Scenario:" in p for p in problems(tree))


def test_a_requirement_needs_exactly_one_tests_line(tree):
    spec = put(tree, "alpha")
    edit(spec, "Tests: crates/a/src/lib.rs\n", "")
    assert any("R1.1 First rule: needs exactly one Tests: line, found 0" in p for p in problems(tree))
    edit(spec, "The kit SHALL do the first thing.\n", "The kit SHALL do the first thing.\n\nTests: no test\n\nTests: no test\n")
    assert any("R1.1 First rule: needs exactly one Tests: line, found 2" in p for p in problems(tree))


def test_the_tests_line_must_be_the_last_line_before_the_scenarios(tree):
    spec = put(tree, "alpha")
    edit(spec, "Tests: crates/a/src/lib.rs\n", "Tests: crates/a/src/lib.rs\n\nMore text.\n")
    assert any("must be the last line of the requirement text" in p for p in problems(tree))


def test_a_tests_path_that_does_not_exist_is_reported(tree):
    put(tree, "alpha", tests="crates/a/src/lib.rs, crates/a/src/gone.rs")
    assert any("'crates/a/src/gone.rs', which does not exist" in p for p in problems(tree))


def test_no_test_is_accepted_and_an_empty_tests_line_is_not(tree):
    spec = put(tree, "alpha", tests="no test")
    assert problems(tree) == []
    edit(spec, "Tests: no test", "Tests:")
    assert any("which does not exist" in p for p in problems(tree))


@pytest.mark.parametrize("number", sorted(TIERED))
def test_a_tiered_capability_needs_a_unit_and_an_integration_path(tree, number):
    put(tree, "tiered", n=number, tests="crates/a/src/lib.rs")
    assert any("needs a test path with tests/integration" in p for p in problems(tree))
    put(tree, "tiered", n=number, tests="crates/a/tests/integration/t.rs")
    assert any("needs a test path outside tests/integration" in p for p in problems(tree))
    # the union over the capability counts, not each requirement
    spec = put(tree, "tiered", n=number, tests="crates/a/src/lib.rs")
    edit(spec, "Tests: no test", "Tests: crates/a/tests/integration/t.rs")
    assert problems(tree) == []


def test_a_capability_outside_the_tiered_set_needs_one_tier_only(tree):
    assert 7 not in TIERED
    put(tree, "plain", n=7, tests="crates/a/src/lib.rs")
    assert problems(tree) == []


# ---- the tooling around the requirements

def test_the_cli_is_pinned_to_an_exact_version_in_its_own_workspace_package():
    package = json.loads((ROOT / "tools" / "reqs" / "package.json").read_text(encoding="utf-8"))
    assert re.fullmatch(r"\d+\.\d+\.\d+", package["devDependencies"]["@fission-ai/openspec"])
    assert "@fission-ai/openspec" not in package.get("dependencies", {})


def recipe(name):
    text = (ROOT / "Justfile").read_text(encoding="utf-8")
    match = re.search(rf"^{re.escape(name)}\b[^\n]*:\n((?:[ \t]+[^\n]*\n?)+)", text, flags=re.MULTILINE)
    assert match, name
    return match.group(1)


def test_the_recipes_run_the_pinned_cli_with_telemetry_off():
    body = recipe("reqs *args")
    assert "OPENSPEC_TELEMETRY=0" in body and "DO_NOT_TRACK=1" in body and "pnpm --silent --filter rigpack-reqs run reqs {{args}}" in body
    validate = recipe("reqs-validate")
    assert "just reqs validate --all --strict --no-interactive" in validate
    assert "just reqs validate --archived --no-interactive" in validate
    assert "openspec" not in validate.replace("just reqs", "")  # no second way to call the CLI


SKILLS = sorted((ROOT / ".agents" / "skills").glob("openspec*/SKILL.md"))


def test_the_skills_exist_and_are_linked_from_the_claude_folder():
    assert SKILLS
    for skill in SKILLS:
        link = ROOT / ".claude" / "skills" / skill.parent.name
        assert link.is_symlink(), link
        assert not pathlib.Path(link.readlink()).is_absolute()
        assert link.resolve() == skill.parent.resolve()


@pytest.mark.parametrize("skill", SKILLS, ids=lambda p: p.parent.name)
def test_each_skill_calls_the_cli_through_just_reqs(skill):
    text = skill.read_text(encoding="utf-8")
    assert "allowed-tools: Bash(just reqs:*)" in text
    # no global call: `openspec <command>` outside a path or a name
    assert not re.findall(r"(?<![/\w.-])openspec (?:list|new|status|instructions|validate|show|archive|init|update|change|spec)\b", text)


def test_the_skills_as_a_whole_call_just_reqs():
    assert sum(skill.read_text(encoding="utf-8").count("just reqs") for skill in SKILLS) > 10


def test_the_config_names_the_schema_and_the_rules_for_the_requirements():
    config = yaml.safe_load((ROOT / "openspec" / "config.yaml").read_text(encoding="utf-8"))
    assert config["schema"] == "spec-driven"
    assert config["skillsScope"] == "project"
    for artifact in ("proposal", "specs", "design", "tasks"):
        assert config["rules"][artifact], artifact
    specs = " ".join(config["rules"]["specs"])
    for word in ("SHALL", "WHEN", "THEN", "Tests:", "never renumbered", "R<n>.<m>"):
        assert word in specs, word
    assert config["operations"]["archive"]["guidance"]
    for word in ("toyclone", "toypacket", "docs/SAFETY.md", "openspec/project.md", "AGENTS.md"):
        assert word in config["context"], word
    assert (ROOT / "openspec" / "specs" / ".gitkeep").is_file()
    assert (ROOT / "openspec" / "changes" / "archive" / ".gitkeep").is_file()
