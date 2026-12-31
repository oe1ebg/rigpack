"""The status documents agree with each other and with the code (issue 27)."""
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / 'tools'))
from check_capability_matrix import table_rows  # noqa: E402


def read(rel):
    return (ROOT / rel).read_text(encoding='utf-8')


def norm(text):
    return re.sub(r'\s+', ' ', text)


def capability(name):
    """The text of one capability of the requirements (the old R<n> row is now a capability file)."""
    return read('openspec/specs/%s/spec.md' % name)


def all_capabilities():
    return '\n'.join(read(str(p.relative_to(ROOT))) for p in sorted((ROOT / 'openspec' / 'specs').glob('*/spec.md')))


def r9_row():
    return capability('gate')


def test_write_path_rule_is_the_same_everywhere():
    for text in (r9_row(), read('AGENTS.md'), read('docs/SAFETY.md'),
                 read('docs/adr/0012-gate-matcher-model-and-image-write-policy.md')):
        assert 'plus the read path' in norm(text)
    for text in (read('openspec/project.md'), all_capabilities(), read('AGENTS.md')):
        flat = norm(text)
        assert 'write path only its `write_set`' not in flat
        assert 'write path admits only its `write_set`' not in flat


def test_r9_acceptance_names_subset_and_equality():
    row = r9_row()
    assert 'subset' in row and 'exactly equal' in row


def test_adr_0014_is_accepted_and_0008_is_marked_superseded():
    assert read('docs/adr/0014-driver-pack-trait-and-rule-order.md').startswith(
        '# 0014. Driver pack trait and rule order of the driver\n\n**Status:** accepted')
    index = read('docs/adr/README.md').splitlines()
    row14 = next(line for line in index if line.startswith('| [0014]'))
    row8 = next(line for line in index if line.startswith('| [0008]'))
    assert '| accepted' in row14
    assert 'superseded by 0014' in row8
    adr8 = read('docs/adr/0008-pack-interface.md')
    status = next(line for line in adr8.splitlines() if line.startswith('**Status:**'))
    assert 'superseded by' in status and '0014-driver-pack-trait-and-rule-order.md' in status
    for original in ('K2 adds `machines()`, `matchers()` and `write_policy()` with defaults, so K1 packs keep compiling.',
                     'K2 extends `Pack` with defaulted methods.'):
        after = adr8[adr8.index(original) + len(original):]
        assert 'superseded by' in after[:300] and '0014-driver-pack-trait-and-rule-order.md' in after[:300]


def test_status_lives_in_the_spec_verdict_only():
    verdict = next(line for line in read('openspec/project.md').splitlines() if line.startswith('**Verdict:**'))
    assert 'K1 done' in verdict and 'K2 done in rigpack' in verdict
    assert 'K4 done' in verdict
    assert '**Status:**' not in read('AGENTS.md')
    assert '**Status:**' not in read('docs/ARCHITECTURE.md')


VERDICT_CLAIM = ('capability rows F1-F23, P1-P20, F24, F25, F26, F27, F28, F29, P21, P22, P23, P24, P25, P26, P27, P28, P29, P30, P31, P32, P33, P34, P35, P36 and P37 covered; '
                 'no capability row of ADR 0032 stays planned, so the done criterion of ADR 0032 applies; '
                 'the ADR 0032 rows are covered by the 1.0 oracle check, and the 24 capability rows of ADR 0033 '
                 '(F30-F38, P38-P52) covered; of the capability rows F39-F50 (from the functional survey of the UI workstream) F40, F42, F44 and F50 are covered and the others are planned for 1.0; '
                 'capability rows P53, P54, P55 and P56 (the Bluetooth transport, ADR 0037) covered; '
                 'ADR 0035 (in-use records in byte accounting) accepted; '
                 'ADR 0036 (the JS packages as git dependencies of a product) accepted; '
                 'ADR 0037 (the Bluetooth transport) accepted')
NEXT_CLAIM = ('next: the milestone check after ADR 0033, the schema review before 1.0, the 1.0 schema freeze, '
              'the switchovers in jayt (owner), and 1.0')
PLANNED_COUNT = 7


def test_verdict_pins_the_capability_row_claim():
    verdict = next(line for line in read('openspec/project.md').splitlines() if line.startswith('**Verdict:**'))
    assert VERDICT_CLAIM in verdict
    assert 'every capability row covered' not in verdict
    assert 'planned for 1.0 by ADR 0033' not in verdict
    assert verdict.count('next:') == 1 and NEXT_CLAIM in verdict
    assert 'Updated:** 2026-12-22' in read('openspec/project.md').splitlines()[2]


def _capability_shape_errors(caps, spec):
    """Return the R19 shape problems of the capability tables as a list of strings."""
    errors = []
    requirements = set(re.findall(r'^\| (R[0-9]+) \|', spec, re.M))
    milestones = {'K0', 'K1', 'K1 catch-up', 'K2', 'K3', 'K4', 'S1', 'S2', 'S3', '1.0'}
    planned = 0
    covered = {'F': 0, 'P': 0}
    for prefix, section in (('F', 'Files and documents'), ('P', 'Radio protocols')):
        rows = table_rows(caps, section)
        ids = [row[0] for row in rows]
        if ids != [prefix + str(n) for n in range(1, len(rows) + 1)]:
            errors.append(('ids', prefix, ids))
        for row in rows:
            if len(row) != 7:
                errors.append(('cells', row[0], len(row)))
                continue
            ident, _, _, req, mile, test, status = row
            rnums = re.findall(r'R[0-9]+', req)
            if not rnums or any(r not in requirements for r in rnums):
                errors.append(('requirement', ident, req))
            parts = [re.sub(r'\s*\(.*\)$', '', p.strip()) for p in mile.split(',')]
            if not mile.strip() or any(p not in milestones for p in parts):
                errors.append(('milestone', ident, mile))
            if not test.strip():
                errors.append(('toy test', ident))
            if status not in ('covered', 'planned', 'pack'):
                errors.append(('status', ident, status))
            if status == 'planned':
                planned += 1
                if mile.strip() != '1.0':
                    errors.append(('planned milestone', ident, mile))
            if status == 'covered':
                covered[prefix] += 1
    if planned != PLANNED_COUNT:
        errors.append(('planned count', planned))
    return errors


def test_capability_rows_have_the_r19_shape():
    caps, spec = read('docs/CAPABILITIES.md'), read('openspec/project.md')
    assert _capability_shape_errors(caps, spec) == []
    for ident in ('F1', 'F23', 'P1', 'P20'):
        row = next(line for line in caps.splitlines() if line.startswith('| %s |' % ident))
        assert row.rstrip().endswith('| covered |'), ident
    assert caps.count('| planned |\n') == PLANNED_COUNT


def test_capability_shape_check_catches_damage():
    caps, spec = read('docs/CAPABILITIES.md'), read('openspec/project.md')
    lines = caps.splitlines()
    p5 = next(i for i, line in enumerate(lines) if line.startswith('| P5 |'))
    p6 = p5 + 1
    f2 = next(i for i, line in enumerate(lines) if line.startswith('| F2 |'))
    f3 = f2 + 1

    def mutate(edit):
        copy = list(lines)
        edit(copy)
        return '\n'.join(copy)

    def swap(copy):
        copy[p5], copy[p6] = copy[p6], copy[p5]

    def drop(copy):
        del copy[p5]

    def empty_milestone(copy):
        cells = copy[f3].split(' | ')
        cells[4] = ''
        copy[f3] = ' | '.join(cells)

    def unknown_milestone(copy):
        cells = copy[f3].split(' | ')
        cells[4] = 'K9'
        copy[f3] = ' | '.join(cells)

    def bad_requirement(copy):
        cells = copy[f3].split(' | ')
        cells[3] = 'R99'
        copy[f3] = ' | '.join(cells)

    p51 = next(i for i, line in enumerate(lines) if line.startswith('| P51 |'))
    p52 = next(i for i, line in enumerate(lines) if line.startswith('| P52 |'))

    # a row that is made planned again, a dropped row and a planned row of a late milestone are all found (the count of
    # planned rows is pinned, so one more planned row is a finding)
    def covered_to_planned(copy):
        copy[p52] = copy[p52].replace('| covered |', '| planned |')

    def drop_covered(copy):
        del copy[p51]

    def planned_late(copy):
        cells = copy[p52].replace('| covered |', '| planned |').split(' | ')
        cells[4] = 'K3'
        copy[p52] = ' | '.join(cells)

    for edit in (swap, drop, empty_milestone, unknown_milestone, bad_requirement, covered_to_planned, drop_covered,
                 planned_late):
        assert _capability_shape_errors(mutate(edit), spec), edit.__name__


STALE = ['still to come', 'is the next change', 'follows with the gate change', 'Later (K2)', 'until the gate change',
         'deferred to the gate change', 'after the gate is seeded', 'come with toypacket',
         "the driver's packet session follows"]


def test_no_stale_still_to_come_sentences():
    for rel in ('AGENTS.md', 'docs/ARCHITECTURE.md', 'docs/SEED.md', 'docs/PACKS.md'):
        flat = norm(read(rel))
        for phrase in STALE:
            assert phrase not in flat, (rel, phrase)


def test_no_retired_requirement_citation_or_dead_link():
    needle = 'R' + '22'
    out = subprocess.run(['git', 'grep', '-n', needle], cwd=ROOT, capture_output=True, text=True,
                         encoding='utf-8')
    assert out.stdout == ''
    for doc in (ROOT / 'docs').rglob('*.md'):
        assert 'spec/README' + '.md' not in doc.read_text(encoding='utf-8'), doc


def test_packs_doc_names_the_trait_homes():
    text = read('docs/PACKS.md')
    assert 'All traits are in `rigpack_codec`' not in text
    assert re.search(r'`GatePack`.*`DriverPack`\)? are in `rigpack_proto`', norm(text))


def test_backticked_repository_paths_exist():
    for rel in ('docs/PACKS.md', 'docs/ARCHITECTURE.md', 'docs/CAPABILITIES.md'):
        for path in re.findall(r'`((?:crates|packs|tools|conformance|spec)/[^`\s]*)`', read(rel)):
            if '<' in path or '*' in path:
                continue
            assert (ROOT / path.rstrip('/')).exists(), (rel, path)


def test_agents_is_in_line_with_the_code():
    text = read('AGENTS.md')
    for word in ('run_session', 'GatePack::ID', 'rigpack-conformance', 'decoded_parse'):
        assert word in text
    assert 'Rust (from K1)' not in text
    layout = text[text.index('## Repository layout'):text.index('## Commands')]
    assert 'planned, see' not in layout
    for manifest in sorted(list((ROOT / 'crates').glob('*/Cargo.toml')) + list((ROOT / 'packs').glob('*/Cargo.toml'))):
        assert manifest.parent.name in layout, manifest.parent.name


def test_adr_0015_is_accepted_and_0013_is_marked_superseded_in_part():
    name15 = '0015-vendor-control-requests-and-packet-stream-adapter.md'
    adr15 = read('docs/adr/' + name15)
    assert adr15.startswith('# 0015. Gated USB vendor control requests and a packet-to-stream adapter\n\n'
                            '**Status:** accepted (owner, decision on #31)\n**Date:** 2026-11-23\n')
    for heading in ('## Context', '## Decision drivers', '## Considered options', '## Decision', '## Consequences'):
        assert '\n%s\n' % heading in adr15, heading
    assert '[ADR 0013](0013-usb-transport.md)' in adr15
    index = read('docs/adr/README.md').splitlines()
    row15 = next(line for line in index if line.startswith('| [0015]'))
    row13 = next(line for line in index if line.startswith('| [0013]'))
    assert row15.endswith('| accepted | 2026-11-23 |') and name15 in row15
    assert 'superseded in part by 0015' in row13
    adr13 = read('docs/adr/0013-usb-transport.md')
    status = next(line for line in adr13.splitlines() if line.startswith('**Status:**'))
    assert status.startswith('**Status:** accepted') and 'superseded in part by' in status and name15 in status
    original = 'The other choice, a pack allowlist for control transfers behind the gate, would need a schema addition (R3)\nand is not taken.'
    after = adr13[adr13.index(original) + len(original):]
    assert 'superseded in part by' in after[:300] and name15 in after[:300]
    # the decision text of 0013 is unchanged: only the two notes were added
    out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/0013-usb-transport.md'], cwd=ROOT,
                         capture_output=True, text=True, encoding='utf-8')
    removed = [line for line in out.stdout.splitlines() if line.startswith('-') and not line.startswith('---')]
    assert all(line.startswith('-**Status:** accepted') for line in removed), removed


def _check_adr_accepted_2026_11_24(name, title):
    adr = read('docs/adr/' + name)
    lines = adr.split('\n')
    assert lines[0] == '# ' + title and lines[1] == ''
    # a later ADR may add a 'superseded in part' note to the status line (ADR 0022 does for 0017)
    assert lines[2].startswith('**Status:** accepted (owner, 2026-11-24)') and lines[3] == '**Date:** 2026-11-24'
    for heading in ('## Context', '## Decision drivers', '## Considered options', '## Decision', '## Consequences'):
        assert '\n%s\n' % heading in adr, heading
    row = next(line for line in read('docs/adr/README.md').splitlines() if line.startswith('| [%s]' % name[:4]))
    assert re.search(r'\| accepted(, [^|]*)? \| 2026-11-24 \|$', row) and name in row
    out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/' + name], cwd=ROOT,
                         capture_output=True, text=True, encoding='utf-8')
    removed = [line for line in out.stdout.splitlines() if line.startswith('-') and not line.startswith('---')]
    assert all(line.startswith(('-**Status:** proposed', '-**Status:** accepted')) for line in removed), removed
    return adr


def test_adr_0016_is_accepted():
    _check_adr_accepted_2026_11_24('0016-table-edits-references-and-derived-values.md',
                                   '0016. Table edits, references and derived values')


def test_adr_0018_is_accepted():
    _check_adr_accepted_2026_11_24('0018-conversion-with-notes-and-build-from-defaults.md',
                                   '0018. Conversion with notes and build from defaults or a template')


def test_adr_0017_is_accepted_and_0014_is_marked_superseded_in_part():
    name17 = '0017-live-get-and-set-through-the-driver.md'
    adr17 = _check_adr_accepted_2026_11_24(name17, '0017. Live get and live set through the driver')
    assert '0014-driver-pack-trait-and-rule-order.md' in adr17
    name14 = '0014-driver-pack-trait-and-rule-order.md'
    adr14 = read('docs/adr/' + name14)
    status = next(line for line in adr14.splitlines() if line.startswith('**Status:**'))
    assert status.startswith('**Status:** accepted') and 'superseded in part by' in status and name17 in status
    anchor = adr14.index('Option 1. `rigpack_proto::DriverPack`')
    before = adr14[max(0, anchor - 400):anchor]
    for needle in ('superseded in part by', name17, 'live_get_machine', 'live_set_machine'):
        assert needle in before, needle
    row14 = next(line for line in read('docs/adr/README.md').splitlines() if line.startswith('| [0014]'))
    assert 'superseded in part by 0017' in row14
    out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/' + name14], cwd=ROOT,
                         capture_output=True, text=True, encoding='utf-8')
    removed = [line for line in out.stdout.splitlines() if line.startswith('-') and not line.startswith('---')]
    assert all(line.startswith('-**Status:** accepted') for line in removed), removed


def _status(text):
    return next(line for line in text.splitlines() if line.startswith('**Status:**'))


def test_adr_0023_is_accepted_and_0014_and_0021_carry_a_note():
    name = '0023-identify-through-the-driver.md'
    adr = read('docs/adr/' + name)
    lines = adr.split('\n')
    assert lines[0] == '# 0023. Identify through the driver'
    assert lines[2] == '**Status:** accepted (owner, 2026-11-25)' and lines[3] == '**Date:** 2026-11-25'
    index = read('docs/adr/README.md').splitlines()
    row = next(line for line in index if line.startswith('| [0023]'))
    assert row.endswith('| accepted (owner, 2026-11-25) | 2026-11-25 |')
    for n in (name, '0014-driver-pack-trait-and-rule-order.md',
              '0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md'):
        out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/' + n], cwd=ROOT,
                             capture_output=True, text=True, encoding='utf-8')
        removed = [line for line in out.stdout.splitlines() if line.startswith('-') and not line.startswith('---')]
        assert all(line.startswith('-**Status:**') for line in removed), (n, removed)
    for n, number in (('0014-driver-pack-trait-and-rule-order.md', '0014'),
                      ('0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md', '0021')):
        assert 'superseded in part by [ADR 0023](0023-identify-through-the-driver.md)' in _status(read('docs/adr/' + n))
        assert 'superseded in part by 0023' in next(line for line in index if line.startswith('| [%s]' % number))


def test_adr_0022_is_accepted_and_the_backup_directory_wording_of_the_others_is_superseded_in_part():
    name22 = '0022-default-backup-folder-for-live-writes-and-reads.md'
    adr22 = _check_adr_accepted_2026_11_24(name22, '0022. Default backup folder for live writes and reads')
    for option in ('**A. A kit default per-user data folder**', '**B. A folder the product supplies.**',
                   '**C. Confirm on first use', '**D. The same default for MCP', '**Keep the required flag.**'):
        assert option in adr22, option
    assert 'Rejected: a prompt breaks scripts and MCP' in adr22
    assert 'invariant 8 is not touched' in norm(adr22).lower()
    index = read('docs/adr/README.md').splitlines()
    for number, name in (('0006', '0006-safety-mechanism-in-kit-rules-in-packs.md'),
                         ('0014', '0014-driver-pack-trait-and-rule-order.md'),
                         ('0017', '0017-live-get-and-set-through-the-driver.md'),
                         ('0020', '0020-cli-radio-entries-and-test-transport-injection.md')):
        text = read('docs/adr/' + name)
        status = _status(text)
        assert 'superseded in part by' in status and name22 in status, name
        assert status.startswith('**Status:** accepted'), name
        row = next(line for line in index if line.startswith('| [%s]' % number))
        assert 'superseded in part by 0022' in row, name
        out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/' + name], cwd=ROOT,
                             capture_output=True, text=True, encoding='utf-8')
        removed = [line for line in out.stdout.splitlines() if line.startswith('-') and not line.startswith('---')]
        assert all(line.startswith('-**Status:** accepted') for line in removed), (name, removed)
    # 0021 is accepted by the owner (2026-11-25) with a note for ADR 0023; its text still says the write tier needs
    # only --allow-write, and it carries no note for 0022
    name21 = '0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md'
    adr21 = read('docs/adr/' + name21)
    assert _status(adr21) == ('**Status:** accepted (owner, 2026-11-25); the line that `radio_identify` is not '
                              'registered is superseded in part by [ADR 0023](0023-identify-through-the-driver.md); '
                              'the line that the lookup, channels and settings tools are not registered is '
                              'superseded in part by [ADR 0031](0031-binding-api-completion.md)')
    assert '--allow-write [--backup-dir DIR]' in adr21
    row21 = next(line for line in index if line.startswith('| [0021]'))
    assert 'superseded in part by 0022' not in row21
    assert row21.endswith('| accepted (owner, 2026-11-25), the line that radio_identify is not registered '
                          'superseded in part by 0023, the line that the lookup, channels and settings tools are not '
                          'registered superseded in part by 0031 | 2026-11-24 |')
    # 0012 and 0018 require no explicit folder and carry no note
    for name in ('0012-gate-matcher-model-and-image-write-policy.md', '0018-conversion-with-notes-and-build-from-defaults.md'):
        assert 'superseded in part by [ADR 0022]' not in read('docs/adr/' + name)


def test_safety_agents_and_spec_agree_on_the_default_backup_folder():
    safety = read('docs/SAFETY.md')
    inv4 = next(line for line in safety.splitlines() if line.startswith('4. '))
    for needle in ('default backup folder', 'accept files', 'temporary directory'):
        assert needle in inv4, needle
    assert 'content-addressed' in safety and 'never deleted by the kit' in safety
    tiers = next(line for line in safety.splitlines() if line.startswith('| write |'))
    assert 'optional' in tiers and 'both needed' not in safety
    agents = norm(read('AGENTS.md'))
    assert 'default backup folder' in agents
    assert 'A live write needs an explicit flag and a backup directory' not in agents
    r10 = capability('transports-driver')
    r14 = capability('mcp-shell')
    assert 'default backup folder' in r10 and 'a live write needs an explicit flag and a backup directory' not in r10
    assert 'A live write without a backup directory is refused' not in r10
    assert '`--allow-write`, `--backup-dir` and a plan token' not in r14 and 'optional override' in r14
    notes = [line for line in read('openspec/notes.md').splitlines() if line.startswith('2026-11-24') and 'ADR 0022' in line]
    assert len(notes) == 1


def _adr_sections(text):
    return [line for line in text.splitlines() if line.startswith('## ')]


def test_packs_doc_does_not_claim_the_whole_capability_matrix():
    packs = norm(read('docs/PACKS.md'))
    assert 'Between them they cover the capability matrix' not in packs
    start = packs.index('The reference packs')
    section = packs[start:]
    assert 'docs/CAPABILITIES.md' in section and '`covered`' in section and '`planned`' in section
    assert 'names its planned pack feature' in section


def test_adr_0026_and_0027_are_shaped_0027_accepted():
    for name, title, status in (('0026-request-driven-write.md', '# 0026. Request-driven write', 'accepted (owner, 2026-11-28)'),
                                ('0027-soft-model-mismatch.md', '# 0027. Soft model mismatch',
                                 'accepted (owner, 2026-11-28)')):
        adr = read('docs/adr/' + name)
        lines = adr.split('\n')
        assert lines[0] == title and lines[2] == '**Status:** ' + status and lines[3] == '**Date:** 2026-11-25'
        for heading in ('## Context', '## Decision drivers', '## Considered options', '## Decision', '## Consequences'):
            assert _adr_sections(adr).count(heading) == 1, (name, heading)
    index = read('docs/adr/README.md').splitlines()
    for number, name, title, status in (('0026', '0026-request-driven-write.md', 'Request-driven write', 'accepted (owner, 2026-11-28)'),
                                        ('0027', '0027-soft-model-mismatch.md', 'Soft model mismatch',
                                         'accepted (owner, 2026-11-28)')):
        assert '| [%s](%s) | %s | %s | 2026-11-25 |' % (number, name, title, status) in index


def test_adr_0026_names_both_options_and_the_invariants():
    adr = read('docs/adr/0026-request-driven-write.md')
    low = norm(adr).lower()
    for term in ('run_session', 'ApprovedImage', 'GatedFrame', 'read back', 'invariant 8'):
        assert term.lower() in low, term
    assert 'A gate matcher that checks each write-path data frame' in adr
    assert 'A pack write machine that serves the requested slices' in adr
    decision = adr.split('## Decision\n', 1)[1].split('\n## ', 1)[0]
    assert decision.lstrip().startswith('Option 2')
    assert "Needs the owner's approval" in norm(adr) or "needs the owner's approval" in norm(adr)


def test_adr_0027_names_three_options_and_quotes_invariant_6():
    adr = read('docs/adr/0027-soft-model-mismatch.md')
    norm_adr = norm(adr)
    options = adr.split('## Considered options\n', 1)[1].split('\n## ', 1)[0]
    assert '1. **Keep the hard refusal' in options
    assert '2. **A variant set that the pack declares at compile time' in options
    assert '3. **A soft level only in the dry run' in options
    decision = adr.split('## Decision\n', 1)[1].split('\n## ', 1)[0]
    assert decision.lstrip().startswith('Option 2')
    inv6 = next(line for line in read('docs/SAFETY.md').splitlines() if line.startswith('6. '))
    sentence = 'The driver refuses to write on a model, image-size or firmware mismatch with the file.'
    assert sentence in norm_adr
    # ADR 0027 quotes the first part of invariant 6; ADR 0033 WP15 (P43, approval (c)) added the status rule to it
    assert inv6.startswith('6. **Refusal on mismatch.** The driver refuses to write on an image-size or firmware '
                           'mismatch with the file, and on a model mismatch unless the models differ only in variant '
                           'fields that the compiled-in pack declares and the operator confirmed that difference '
                           'explicitly for this write. ')
    for word in ('verification status', 'approval (c)', 'model-unverified', 'model-unknown', 'model-write-not-allowed',
                 'model-read-not-allowed', '--allow-unverified', 'explicit', 'per write', 'No gate is widened',
                 'approval (e)', '2026-11-30', 'model_compatibility', 'write_as_is', 'model-conversion-failed',
                 'model-string-mismatch', 'widened', 'compile-time pack data'):
        assert word in inv6, word
    for code in ('model-mismatch', 'firmware-mismatch', 'size-mismatch', 'backup-unknown'):
        assert code in adr, code
    assert 'step 5' in norm_adr.lower()
    assert 'needs the owner\'s approval' in norm_adr
    assert 'stay hard refusals' in norm_adr and 'compile-time pack data only' in norm_adr


def test_capability_rows_p26_and_p34_link_their_adrs_p34_covered():
    caps = read('docs/CAPABILITIES.md').splitlines()
    for row_id, name in (('P26', 'adr/0026-request-driven-write.md'), ('P34', 'adr/0027-soft-model-mismatch.md')):
        row = next(line for line in caps if line.startswith('| %s |' % row_id))
        status = '| covered |'
        assert name in row and row.endswith(status) and 'needs an ADR' not in row
        assert (ROOT / 'docs' / name).is_file()


def test_spec_notes_last_line_records_the_adr_proposals():
    lines = read('openspec/notes.md').splitlines()
    assert any(
        line.startswith('2026-11-25') and 'ADR 0026' in line and 'ADR 0027' in line
        for line in lines
    )


def test_adr_0028_is_accepted_in_file_and_index():
    adr = read('docs/adr/0028-radio-sessions-in-the-js-binding.md').splitlines()
    assert adr[2] == '**Status:** accepted (owner, 2026-11-25)'
    assert adr[3] == '**Date:** 2026-11-25'
    index = read('docs/adr/README.md').splitlines()
    row = '| [0028](0028-radio-sessions-in-the-js-binding.md) | Radio sessions in the JS binding | accepted (owner, 2026-11-25) | 2026-11-25 |'
    assert row in index


def test_one_session_core_with_run_session_as_native_pump():
    for rel in ('AGENTS.md', 'docs/SAFETY.md'):
        text = norm(read(rel))
        assert 'the one session core' in text, rel
        assert 'run_session' in text and 'native pump' in text, rel
        assert 'no second loop' in text, rel


def test_adr_0029_is_accepted_in_the_file_and_the_index():
    assert read('docs/adr/0029-releases.md').startswith('# 0029. Releases of the kit\n\n**Status:** accepted')
    row = next(line for line in read('docs/adr/README.md').splitlines() if line.startswith('| [0029]'))
    assert '| accepted |' in row


def _verdict():
    return next(line for line in read('openspec/project.md').splitlines() if line.startswith('**Verdict:**'))


def test_verdict_says_k3_is_done_and_the_next_items_lead_to_1_0():
    verdict = _verdict()
    assert "K3 done (built: table edits R21, conversion and build from defaults F18, F19, the Python and wasm/JS " \
        "bindings, the CLI and MCP shells, the test product's wheel, npm package and CLI, releases R17 under " \
        "ADR 0029; the binding API is complete in every shell, ADR 0031)" in verdict
    assert 'shell catch-up recorded (R2, no drift up to jayt a781aa1)' in verdict
    assert NEXT_CLAIM + '; K4 done' in verdict
    for kept in ('K0 done, K1 done, K2 done in rigpack (comms seed, gate, driver, partial write, live set; '
                 'catch-up recorded, no drift up to jayt 46dd161), the comms freeze in jayt waits (ADR 0010)',
                 VERDICT_CLAIM, 'K4 done (the UI shell rigpack-ui, with an end-to-end test in Chromium)'):
        assert kept in verdict
    for gone in ('K3 open', 'K3 codec parts done', 'next: the comms and shell freezes in jayt', 'next: K3 shells', 'K3 shell-layer catch-up',
                 'next: the planned binding-API functions', 'and the Python, CLI and MCP edit functions (R12, R14)'):
        assert gone not in verdict


def test_the_close_check_is_one_entry_with_six_met_rows():
    lines = read('openspec/notes.md').splitlines()
    entries = [i for i, line in enumerate(lines)
               if re.match(r'\d{4}-\d{2}-\d{2} K3 close check against ADR 0031 section 9', line)]
    assert len(entries) == 1
    table = []
    for line in lines[entries[0] + 1:]:
        if re.match(r'\d{4}-\d{2}-\d{2} ', line):
            break
        if line.startswith('|'):
            table.append([c.strip() for c in line.strip('|').split('|')])
    assert table[0] == ['part', 'evidence', 'met']
    rows = table[2:]
    assert len(rows) == 6 and all(r[2] == 'yes' and r[1] for r in rows)


def test_no_doc_says_the_edit_functions_are_wasm_js_only_or_the_tools_are_missing():
    import glob
    paths = ['AGENTS.md', 'openspec/project.md', 'README.md'] + sorted(
        str(pathlib.Path(p).relative_to(ROOT)) for p in glob.glob(str(ROOT / 'docs' / '*.md')))
    for rel in paths:
        if not (ROOT / rel).is_file():
            continue
        flat = norm(read(rel))
        for phrase in ('for the shells `wasm` and `js` only', 'wasm and js only', 'wasm/js only',
                       'Python does not export', 'lookup tool group is absent',
                       'planned for Python, the CLI and the MCP server'):
            assert phrase not in flat, (rel, phrase)


def test_testkit_npm_lines_are_current():
    for rel in ('AGENTS.md', 'docs/ARCHITECTURE.md'):
        assert 'the npm part of testkit is planned' not in norm(read(rel)), rel
    agents = read('AGENTS.md')
    assert '`products/testkit/wasm`' in agents and 'ADR 0029' in agents
    assert 'Transports and machines are planned' not in norm(read('docs/ARCHITECTURE.md'))


def test_spec_notes_record_the_k3_check_with_a_table():
    lines = read('openspec/notes.md').splitlines()
    entries = [i for i, line in enumerate(lines) if re.match(r'\d{4}-\d{2}-\d{2} K3 check against SPEC', line)]
    assert len(entries) == 1
    rest = lines[entries[0] + 1:]
    header = next(line for line in rest if line.startswith('|'))
    assert [c.strip() for c in header.strip('|').split('|')] == ['part', 'evidence', 'met']


R13_WORDING = ('The CLI has the file subcommands, the radio subcommands, the `mcp` subcommand, the lookup subcommands '
               '`lookup`, `search`, `describe`, `version` and `link`, and the edit subcommands `channels` (list, get, '
               'set, delete) and `settings` (get, set). Edit subcommands write to a named file or to stdout and never '
               'change their input. `ports` shows the port class.')


def test_adr_0031_is_accepted_and_r13_carries_its_wording_word_for_word():
    name = '0031-binding-api-completion.md'
    adr = read('docs/adr/' + name)
    assert _status(adr) == '**Status:** accepted (owner, 2026-11-27)'
    row = next(line for line in read('docs/adr/README.md').splitlines() if line.startswith('| [0031]'))
    assert row.endswith('| accepted (owner, 2026-11-27) | 2026-11-27 |')
    assert R13_WORDING in norm(adr)
    # The one sentence of the old R13 row is split over R13.3 to R13.7 of the capability `cli-shell`.
    r13 = norm(capability('cli-shell'))
    for piece in ('The CLI SHALL have the file subcommands, the radio subcommands and the `mcp` subcommand.',
                  'The CLI SHALL have the lookup subcommands `lookup`, `search`, `describe`, `version` and `link`.',
                  'The CLI SHALL have the edit subcommands `channels` (list, get, set, delete, add, duplicate, move and set-many) '
                  'and `settings` (get, set).',
                  'Edit subcommands SHALL write to a named file or to stdout and SHALL NOT change their input',
                  'The `ports` subcommand SHALL show the port class'):
        assert piece in r13, piece
    assert "jayt's exit codes" in r13 and '`--json`' in r13
    assert 'a product SHALL set the binary name and the packs' in r13
    assert 'The test CLI SHALL run every subcommand against the synthetic fixtures and fake radios.' in r13
    for n in (name, '0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md'):
        out = subprocess.run(['git', 'diff', '--unified=0', 'HEAD', '--', 'docs/adr/' + n], cwd=ROOT,
                             capture_output=True, text=True, encoding='utf-8')
        changed = [line for line in out.stdout.splitlines()
                   if line[:1] in '+-' and not line.startswith(('---', '+++'))]
        assert all(line[1:].startswith('**Status:**') for line in changed), (n, changed)


def test_capability_row_p32_is_covered_and_names_its_tests_and_scenarios():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P32 |'))
    assert row.endswith('| covered |')
    # a unit test of the driver, the loader and a pack, and the integration scenarios of both packs
    for name in ('driver::readback_tests', 'tests::readback', 'tests::diagnostics', 'readback_tolerated',
                 'readback_outside_mask', 'readback_outside_range', 'drift_refused', 'toypacket'):
        assert name in row, name
    assert row.count('| planned |') == 0


def test_capability_row_p26_is_covered_and_says_the_driver_checks_before_the_gate():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P26 |'))
    assert row.endswith('| covered |')
    norm_row = norm(row)
    assert 'the driver checks each data frame against the approved image before the gate' in norm_row
    assert 'the gate admits a data frame only if its bytes equal' not in norm_row
    # unit and integration tests are named
    for name in ('tests::request_write', 'radio_tests::request_driven', 'request_write_tests', 'served-bytes-differ',
                 'tests/integration/request_write.rs', 'success', 'out_of_image', 'toypacket'):
        assert name in row, name
    verdict = next(line for line in read('openspec/project.md').splitlines() if line.startswith('**Verdict:**'))
    assert 'P25, P26, P27' in verdict


def test_adr_0026_is_accepted_and_adr_0032_notes_approval_a():
    adr = read('docs/adr/0026-request-driven-write.md').split('\n')
    assert adr[2] == '**Status:** accepted (owner, 2026-11-28)'
    note = ('approval (a) given on 2026-11-28 in the form of ADR 0026 option 2 (driver check before the gate; '
            'gate and twin unchanged)')
    assert note in read('docs/adr/0032-capability-rows-for-1-0.md').split('\n')[2]
    assert note in read('docs/adr/README.md')


def test_safety_names_the_data_frame_check_the_error_code_and_the_serving_rule():
    safety = read('docs/SAFETY.md')
    assert safety.count('served-bytes-differ') == 2
    assert 'A request-driven machine (schema 0.3.15) serves slices only from the `ApprovedImage`.' in safety
    row = next(line for line in safety.splitlines() if line.startswith('| 8a |'))
    assert row.endswith('| `served-bytes-differ` |') and 'before the gate' in row
    assert any(line.startswith('| `served-bytes-differ` |') for line in safety.splitlines())


def test_capability_row_p33_is_covered_and_names_its_tests_and_scenarios():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P33 |'))
    assert row.endswith('| covered |')
    for name in ('tests::generated', 'tests::generated_driver', 'generated_write', 'generated_readback_wrong',
                 'generated_readback_outside', 'packet_driver.rs', 'write.test.ts', 'toypacket'):
        assert name in row, name


def test_capability_row_p30_is_covered_and_names_its_tests_and_scenarios():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P30 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('live_set_tests', 'driver::live_set_tests', 'tests/integration/live_set.rs', 'conformance/toyclone/live_set/',
                 'live-link-not-opted-in', 'live-interrupted', 'live-restore-failed', 'interrupt_before_set',
                 'restore_after_error', 'DriverPack::live_set_options', 'TC1C'):
        assert name in row, name
    verdict = next(line for line in read('openspec/project.md').splitlines() if line.startswith('**Verdict:**'))
    assert 'P29, P30, P31, P32' in verdict and 'no capability row of ADR 0032 stays planned' in verdict


def test_safety_names_the_restore_the_link_item_and_the_new_codes_and_adr_0032_notes_approval_d():
    safety = norm(read('docs/SAFETY.md'))
    assert 'restores each temporary item that this session changed' in safety
    assert 'on success, on error or on interrupt' in safety
    assert 'every restore frame is the item\'s own declared set command filled with the old value, a gated frame of the pack\'s write-path gate' in safety
    assert 'the link item goes last, on its own write-path session after the read-back and after every restore, with no read-back' in safety
    assert 'the result lists it as not read back' in safety
    assert 'Every other difference still ends with the documented error and a non-zero exit' in safety
    for code in ('live-link-not-opted-in', 'live-interrupted', 'live-restore-failed'):
        assert any(line.startswith('| `%s` |' % code) for line in read('docs/SAFETY.md').splitlines()), code
    adr = read('docs/adr/0032-capability-rows-for-1-0.md').split('\n')
    assert 'approval (d) given on 2026-11-28' in adr[2]
    # the decision text is unchanged: the safety changes stay listed as they were
    assert '(d)' in read('docs/adr/0032-capability-rows-for-1-0.md')


def test_capability_rows_p31_and_f25_are_covered_and_name_their_tests_and_scenarios():
    rows = {line.split(' | ')[0]: line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith(('| P31 |', '| F25 |'))}
    assert set(rows) == {'| P31', '| F25'}
    for row in rows.values():
        assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('restore_tests', 'tests/integration/restore.rs', 'conformance/toyclone/restore/', 'restore-restart-timeout',
                 'restore-not-declared', 'backup-not-radio-read', 'DriverPack::restore', 'new_file_refused', 'TC1C'):
        assert name in rows['| P31'] + rows['| F25'], name


def test_safety_has_one_restore_row_and_the_three_new_codes_and_keeps_rule_9_unchanged():
    safety = read('docs/SAFETY.md')
    row = next(line for line in safety.splitlines() if line.startswith('| 10a |'))
    assert "the restore run's own bounded reopen: one line open per probe" in norm(row) and 'read path' in row
    assert 'rule 9 and its only reopen stay as they are for the write step' in norm(row)
    assert next(line for line in safety.splitlines() if line.startswith('| 9 |')).endswith('| `reconnect-exhausted` |')
    for code in ('backup-not-radio-read', 'restore-not-declared', 'restore-restart-timeout'):
        assert any(line.startswith('| `%s` |' % code) for line in safety.splitlines()), code


ADR33 = '0033-capability-rows-from-the-1-0-oracle-check.md'
NEW_ROWS = ['F%d' % n for n in range(30, 39)] + ['P%d' % n for n in range(38, 53)]

COVERED_ROWS = ['F30', 'F31', 'F32', 'F33', 'F34', 'F35', 'F36', 'F37', 'F38', 'P38', 'P40', 'P41', 'P39', 'P42', 'P43', 'P44', 'P45', 'P46', 'P47', 'P48', 'P49', 'P50', 'P51', 'P52']


def test_adr_0033_is_accepted_shaped_and_indexed():
    adr = read('docs/adr/' + ADR33)
    lines = adr.split('\n')
    assert lines[0] == '# 0033. Capability rows from the 1.0 oracle check'
    assert lines[2] == '**Status:** accepted (owner, 2026-11-29)' and lines[3] == '**Date:** 2026-11-28'
    for heading in ('## Context', '## Decision drivers', '## Considered options', '## Decision', '## Consequences'):
        assert _adr_sections(adr).count(heading) == 1, heading
    context = adr.split('## Context\n', 1)[1].split('\n## ', 1)[0]
    for counts in ('| A | 80 | 73 | 5 | 0 | 2 |', '| B | 91 | 61 | 23 | 3 | 4 |'):
        assert counts in context, counts
    assert 'Nothing at run time widens a gate.' in adr
    assert 'No floor in `tools/coverage_floors.json` is lowered' in adr
    rows = '| [0033](%s) | Capability rows from the 1.0 oracle check | ' % ADR33
    assert any(line.startswith(rows) and line.endswith('| 2026-11-28 |') for line in read('docs/adr/README.md').splitlines())


def test_every_planned_row_is_in_the_adr_0033_rows_table_once():
    adr = read('docs/adr/' + ADR33)
    table = [line for line in adr.split('### Work packages', 1)[0].splitlines() if line.startswith('| ')]
    for ident in NEW_ROWS:
        assert len([line for line in table if line.startswith('| %s |' % ident)]) == 1, ident
    caps = read('docs/CAPABILITIES.md').splitlines()
    planned = [line.split(' | ')[0][2:] for line in caps if line.endswith('| planned |')]
    survey = ['F%d' % n for n in range(39, 51) if n not in (40, 41, 42, 44, 50)]
    assert planned == survey + [i for i in NEW_ROWS if i not in COVERED_ROWS]
    approvals = {line.split(' | ')[0][2:] for line in table if ' | yes: approval (' in line}
    assert approvals == {'P38', 'P39', 'P43', 'P44', 'P45'}
    safety = [line.split(' | ')[0][2:] for line in caps if line.startswith('| P') and '(safety)' in line.split(' | ')[1]]
    assert [i for i in safety if i in NEW_ROWS] == ['P39', 'P43', 'P44', 'P45', 'P48', 'P49']
    p52 = next(line for line in caps if line.startswith('| P52 |'))
    assert 'candidate: maybe a product feature' not in p52
    assert 'a counter across radios is the product' in p52 and p52.endswith('| covered |')
    for ident in NEW_ROWS:
        assert re.search(r'\b%s\b' % ident, adr), ident


def test_capability_row_p52_is_covered_and_names_tests_in_both_tiers():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P52 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('tests::operator_value::', 'stamped_write', 'packet_driver.rs', 'test_conformance_protocol.py',
                 'write.test.ts', 'mcp_write_tests::'):
        assert name in row, name
    safety = read('docs/SAFETY.md')
    assert 'never remembered' not in safety or 'Nothing is remembered.' in safety
    for text in ('never a permission', 'operator-value-missing', 'counter across radios is the product'):
        assert text in norm(safety), text
    adr_index = read('docs/adr/README.md')
    assert 'owner\'s decision of 2026-12-01' in adr_index
    for rel in ('AGENTS.md', 'docs/ARCHITECTURE.md'):
        assert 'operator' in norm(read(rel)), rel
    notes = read('openspec/notes.md').splitlines()
    assert sum(1 for line in notes if line.startswith('2026-12-01 WP20 ')) == 1


def test_capability_row_p50_is_covered_and_names_tests_in_both_tiers():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P50 |'))
    assert row.endswith('| covered |')
    for name in ('tests::pcapng', 'tests::wire_log', 'capture_pcapng.rs', '--wire-log', 'test_conformance_capture.py',
                 'conformance/toyclone/capture_export/', 'cut at every byte position'):
        assert name in row, name
    # the named integration files exist
    for rel in ('crates/rigpack-io/tests/integration/capture_pcapng.rs',
                'crates/rigpack-cli/tests/integration/capture_pcapng.rs',
                'products/testkit/py/tests/integration/test_conformance_capture.py',
                'products/testkit/py/tests/unit/test_capture.py'):
        assert (ROOT / rel).is_file(), rel


def test_capability_row_p39_is_covered_and_names_tests_in_both_tiers_and_p5_the_password_request():
    caps = read('docs/CAPABILITIES.md').splitlines()
    p39 = next(line for line in caps if line.startswith('| P39 |'))
    assert p39.endswith('| covered |') and p39.count('| planned |') == 0
    for name in ('tests::report::a_leave_outcome', 'radio_tests::the_mode_follows_the_machine', 'leave.rs',
                 'conformance/toypacket/leave/', 'test_make_fixtures_toypacket.py'):
        assert name in p39, name
    p5 = next(line for line in caps if line.startswith('| P5 |'))
    assert p5.endswith('| covered |')
    for name in ('a_password_request_at_the_enter_step_ends_the_run_after_one_frame',
                 'a_password_request_ends_the_machine_at_the_enter_step_after_one_frame',
                 'the_password_request_sends_the_enter_frame_then_the_leave_and_nothing_else'):
        assert name in p5, name
    for rel in ('crates/rigpack-io/tests/integration/leave.rs', 'packs/toypacket/tests/integration/radio.rs'):
        assert (ROOT / rel).is_file(), rel


def test_the_safety_document_describes_the_leave_after_a_failure_and_the_interrupted_code():
    safety = norm(read('docs/SAFETY.md'))
    for text in ('Leave the mode after a failure', 'sends the pack\'s declared leave frame once after any error, '
                 'interrupt or disconnect', 'the cancel frames of a subscribing read session', 'never retried',
                 'never reopens or reconnects to send it', 'No leave is sent when the mode was never entered',
                 'No gate rule, allowlist, write set or gate semantics changed', '`answered`', '`unanswered`',
                 '`unsent`', '`refused`', 'never changes the error\'s code',
                 'A possibly entered mode gets one leave frame too (R10.23)', 'no second enter frame is sent',
                 'only the prepared read with an enter step does', 'when the machine does not report entering'):
        assert text in safety, text
    packs = norm(read('docs/PACKS.md'))
    for text in ('`Mode::Entering`', 'counts as possibly entered', '(R10.23)',
                 'must be harmless to a radio that never entered the mode'):
        assert text in packs, text
    assert any(line.startswith('| `interrupted` |') for line in read('docs/SAFETY.md').splitlines())


def test_the_safety_document_names_the_identify_and_restore_interrupts_and_the_read_back_rule():
    safety = norm(read('docs/SAFETY.md'))
    for text in ('Driver::identify_interruptible', 'Driver::restore_interruptible',
                 'No interruptible write skips the read-back of a write that was sent',
                 'The CLI binary turns Ctrl-C into the same handle', 'step `restart`', '`live-interrupted`'):
        assert text in safety, text
    assert 'are not interrupted by a binding' not in safety.replace('The diagnostic, record, file and device-info '
                                                                    'reads are not interrupted by a binding', '')
    api = norm(read('spec/dictionary/binding_api.json'))
    assert 'Python `identify`, `read`, `write` and `restore` check for a pending Ctrl-C' in api
    assert '`Extension::opens_radio`' in safety
    assert 'Identify reads the event as noted' not in api


def test_capability_row_p38_is_covered_and_names_tests_of_both_packages_in_both_tiers():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P38 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('tests::fixed_padded', 'tests::padded_gate', 'radio_tests::padded_write', 'test_protocol_gate.py',
                 'conformance/toyclone/gate/corpus.json', 'conformance/toypacket/padded_write/', 'tests/integration/radio.rs',
                 'rigpack-proto', 'rigpack-pack-toypacket'):
        assert name in row, name


def test_the_adr_index_records_approval_a_of_adr_0033_with_its_date():
    row = next(line for line in read('docs/adr/README.md').splitlines() if line.startswith('| [0033]('))
    assert 'approval (a) given on 2026-11-30' in row
    assert row.startswith('| [0033](%s) | Capability rows from the 1.0 oracle check | accepted (owner, 2026-11-29)' % ADR33)
    assert row.endswith('| 2026-11-28 |')


def test_safety_states_the_padded_request_rule_of_invariant_1():
    inv1 = norm(next(line for line in read('docs/SAFETY.md').splitlines() if line.startswith('1. ')))
    for sentence in (
            'an allow entry that names a compile-time `request_framing` admits only a frame of exactly that framing\'s size, '
            'whose length field gives a valid length inside the frame, whose every byte from the valid length up to the '
            'checksum is the declared pad byte, and whose last byte is the sum8 of the declared coverage',
            'its match, opt-in, targets, session bounds and refinement then decide on the valid bytes exactly as they '
            'decide an unpadded frame, and any mismatch means the entry does not match',
            'Such an entry never admits an unpadded frame, and an entry without `request_framing` sees the whole frame as before',
            'Deny entries are checked against the whole frame and against the valid bytes, so padding can neither carry nor '
            'hide a command',
            'The gated frame is the whole padded frame'):
        assert sentence in inv1, sentence
    inv10 = norm(next(line for line in read('docs/SAFETY.md').splitlines() if line.startswith('10. **Differential')))
    assert 'the corpus holds padded cases of the padded request form' in inv10


def test_capability_row_p45_is_covered_and_names_tests_in_both_tiers():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P45 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('tests::compat', 'write_policy', 'compat.rs', 'compat_refused', 'compat_as_is', 'compat_convert',
                 'a_rule_runs_by_its_key', 'conformance/toyclone/driver/compat_convert/'):
        assert name in row, name
    for rel in ('crates/rigpack-io/tests/integration/compat.rs', 'crates/rigpack-proto/src/tests/compat.rs'):
        assert (ROOT / rel).is_file(), rel
    safety = read('docs/SAFETY.md')
    inv6 = next(line for line in safety.splitlines() if line.startswith('6. '))
    assert 'approval (e)' in inv6 and '2026-11-30' in inv6


def test_capability_row_p44_is_covered_and_names_tests_in_both_tiers():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P44 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('tests::preserve', 'write_policy::preserve', 'preserve_merge', 'preserve_clone',
                 'preserve_readback_mismatch', 'conformance/toyclone/driver/', 'preserve.rs'):
        assert name in row, name
    for rel in ('crates/rigpack-io/tests/integration/preserve.rs', 'crates/rigpack-proto/src/tests/preserve.rs'):
        assert (ROOT / rel).is_file(), rel
    safety = read('docs/SAFETY.md')
    section = safety.split('### Radio-owned parts (schema 0.3.26, P44, ADR 0033 approval (d))', 1)[1].split('\n## ', 1)[0]
    for word in ('compile-time pack data', 'only takes bytes or masked bits', 'never widens', 'clone', 'off by default',
                 'before the image policy check', 'preserve-refused', 'clone-not-declared'):
        assert word in norm(section), word


def test_capability_row_p48_is_covered_and_names_tests_in_both_tiers_and_safety_names_the_guard():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P48 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('driver::secret_tests', 'secret::without_the_flag', 'secret_refused', 'secret_allowed', 'driver.rs', 'core.rs'):
        assert name in row, name
    safety = norm(read('docs/SAFETY.md'))
    for text in ('### Secret guard (ADR 0033 WP18, P48)', '`secret-differs` (exit code 4)', 'never a byte value',
                 'It is off by default and never remembered', 'never a gate, an allowlist, a write set, the image policy',
                 'The restore run has no such option and does not run the guard'):
        assert norm(text) in safety, text


def test_capability_row_p49_is_covered_and_names_tests_in_both_tiers_and_safety_names_the_stored_payload():
    row = next(line for line in read('docs/CAPABILITIES.md').splitlines() if line.startswith('| P49 |'))
    assert row.endswith('| covered |') and row.count('| planned |') == 0
    for name in ('driver::payload_tests', 'payload::the_stored_payload_equals_the_image', 'payload_stored',
                 'payload_second', 'driver.rs', 'core.rs'):
        assert name in row, name
    safety = norm(read('docs/SAFETY.md'))
    for text in ('### Stored payload and plan (ADR 0033 WP19, P49)', '`payload-exists-different`', '`payload-io`',
                 'is never overwritten', 'A dry run stores nothing', 'before any write-path frame',
                 'carry a required `stored_payload` record'):
        assert norm(text) in safety, text


def test_the_safety_document_describes_the_event_subscriptions():
    safety = norm(read('docs/SAFETY.md'))
    for text in ('Event subscriptions', 'subscription opt-in', 'Only read runs subscribe', 'never send a subscribe or cancel frame',
                 'Subscribe after open', 'Cancel before leave', 'also after a failure, an interrupt or a disconnect',
                 'A failed frame is a warning', 'subscription_warnings', 'Events stay information only'):
        assert text in safety, text
    assert any(line.startswith('| P59 |') for line in read('docs/CAPABILITIES.md').splitlines())


def test_the_safety_document_nests_the_credential_frames_with_the_subscriptions():
    safety = norm(read('docs/SAFETY.md'))
    for text in ('Credential frames and the per-run secret', 'unlock, subscribe, data, cancel, re-lock, leave',
                 'unlock-refused', 'relock-failed', 'the radio may be left unlocked'):
        assert text in safety, text
    caps = read('docs/CAPABILITIES.md').splitlines()
    rows = [line.split('|')[1].strip() for line in caps if line.startswith('| P')]
    assert 'P60' in rows and rows.index('P60') == rows.index('P59') + 1


def test_the_development_guide_describes_the_freeze_check_and_the_log_ends_with_its_line():
    text = norm(read('docs/DEVELOPMENT.md'))
    for word in ('check_schema_freeze.py', 'spec/schema/frozen.json', 'approval line', '`owner`', '`date`', '`schema`',
                 '`change`', '--base REF', 'origin/main', 'fails in every environment', 'protected path'):
        assert word in text, word
    notes = read('openspec/notes.md').splitlines()
    wp3 = [i for i, line in enumerate(notes) if line.startswith('2026-12-10 ADR 0041 step 2, WP3 ')]
    assert len(wp3) == 1 and notes[wp3[0] - 1].startswith('2026-12-10 ADR 0041 step 2, WP2 ')
    assert 'ADR 0005' in notes[wp3[0]] and 'not edited' in notes[wp3[0]]


def test_the_freeze_wording_is_in_spec_and_the_docs():
    spec = read('openspec/project.md')
    row = next(line for line in spec.splitlines() if line.startswith('| 1.0 |'))
    assert 'reads a radio through the kit' in row and row.endswith('| tagged `v1.0.0` |')
    assert 'ADR 0041' in row and 'spec/schema/frozen.json' in row and 'frozen at major 1' in row
    entry = next(line for line in spec.splitlines() if line.strip().startswith('- schema changes after 1.0'))
    for word in ('ADR 0041', 'editorial changes included', 'approval line in the frozen record',
                 'same commit', 'never counts', 'new major version', 'superseding or amending ADR'):
        assert word in entry, word
    dev = norm(read('docs/DEVELOPMENT.md'))
    for word in ('Change classes after 1.0', 'ADR 0041', 'ADR 0005', 'Editorial or no-op', 'Additive optional property',
                 'New definition', 'Breaking', 'a patch is not compared', 'rules before 1.0',
                 'a superseding or amending ADR', 'A factory run never counts as approval'):
        assert word in dev, word
    arch = read('docs/ARCHITECTURE.md')
    assert '## Schema versions and the 1.0 freeze' in arch and 'ADR 0041' in arch
    assert 'spec/schema/frozen.json' in arch and 'DEVELOPMENT.md#schema-versions' in arch
    assert '**Status:**' not in arch


def test_the_expected_plan_option_is_named_the_same_in_every_text():
    """ADR 0044 S2: one name per shell, and the safety document says what the refusal and the digest are."""
    binding = json.loads(read('spec/dictionary/binding_api.json'))['machines']['doc']
    for text in (binding, read('AGENTS.md'), read('docs/SAFETY.md')):
        for name in ('--expected-plan', 'expected_plan', 'expectedPlan'):
            assert name in text
    assert 'expectedPlan' in read('packages/rigpack-js/README.md')
    safety = read('docs/SAFETY.md')
    for word in ('plan-differs', 'plan_digest', 'image_sha256', 'backup folder', 'per-run secret'):
        assert word in safety
    assert 'plan-differs' in binding and 'restore has no such option' in binding


def test_the_ui_write_panel_is_described_the_same_in_every_text():
    """ADR 0044 step 5: the UI is no longer read only; one write panel in the advanced shell, nothing else."""
    safety = norm(read('docs/SAFETY.md'))
    for word in ('The UI write workflow', 'the core stays the only authority', 'expectedPlan', 'plan-differs', 'change secret',
                 'requestBackup', 'there is no retry control', 'only the advanced shell has the control'):
        assert word.lower() in safety.lower(), word
    row = capability('ui-shell')
    assert 'no control changes a radio until a write-safety ADR' not in row
    for word in ('ADR 0044', 'The simplified shell SHALL have no write control',
                 'Restore, live get and live set SHALL stay out of the UI'):
        assert word in row, word
    for name in ('packages/rigpack-ui/README.md', 'packages/rigpack-ui/tests/e2e/README.md', 'docs/ARCHITECTURE.md',
                 'docs/DEVELOPMENT.md', 'AGENTS.md'):
        text = read(name)
        assert 'no write, no live flag, no write plan' not in text, name
        assert 'There is no write to a radio' not in text, name
    for name in ('packages/rigpack-ui/README.md', 'docs/ARCHITECTURE.md', 'AGENTS.md'):
        assert 'requestBackup' in read(name), name
    assert 'read only, with an e2e test' not in read('AGENTS.md')
    notes = [line for line in read('openspec/notes.md').splitlines() if line.startswith('2026-12-15 UI workstream step 5 ')]
    assert len(notes) == 1


def test_editor_needs_table_is_well_formed():
    caps = read('docs/CAPABILITIES.md')
    assert caps.count('\n## ') and caps.rstrip().split('\n## ')[-1].startswith('Editor needs')
    rows = table_rows(caps, 'Editor needs')
    assert [r[0] for r in rows] == ['N%d' % n for n in range(1, 19)]
    matrix = {r[0] for s in ('Files and documents', 'Radio protocols') for r in table_rows(caps, s)}
    for row in rows:
        assert len(row) == 5, row[0]
        assert row[2] in ('one', 'both', 'open'), row[0]
        assert row[3] in ('none', 'open') or all(i in matrix for i in row[3].split(', ')), row[0]
        assert row[4] == 'not assigned' or all(s in ('#350', '#351', '#352') for s in row[4].split(', ')), row[0]
    assert '- N3:' in caps and '- F49:' in caps and '- F50:' in caps


def test_driver_requirements_follow_the_adrs():
    r10 = capability('transports-driver')

    def req(rid):
        return r10.split('### Requirement: %s ' % rid)[1].split('\n### Requirement: ')[0]

    r101 = req('R10.1')
    assert 'typed control values' in r101 and 'only vendor requests that the gate created' in r101
    assert 'raw fields of a control transfer' in r101 and 'with control transfers' not in r101
    r1012 = req('R10.12')
    assert 'operator confirms for this write' in r1012 and 'model_compatibility' in r1012
    r1013 = req('R10.13')
    for word in ('volatile ranges', 'per-bit masks', 'commit-rewritten ranges'):
        assert word in r1013, word
    assert 'Requirement: R10.15 ' in r10 and 'Bluetooth' in req('R10.15')
    assert 'Requirement: R10.16 ' in r10 and 'radio_owned' in req('R10.16')
    for section in ('minimum_firmware', 'readback', 'generated', 'request_write', 'operator_values', 'live_set',
                    'variant_set', 'model_compatibility', 'restore', 'model_access'):
        assert section in req('R10.16'), section
    assert 'Requirement: R10.17 ' in r10 and 'turn the declaration check' in req('R10.17')
    assert 'Requirement: R10.18 ' in r10 and 'resolve' in req('R10.18')


def test_the_docs_state_the_limits_of_the_discard_window_and_the_connect_order():
    safety, packs = read('docs/SAFETY.md'), read('docs/PACKS.md')
    for text in (safety, packs):
        assert 'empty receive of a USB packet link' in text
        assert 'older bytes can remain' in text
        assert 'unlock step comes before the connect frame' in text
        assert 'only after the line opens' in text


def test_the_readme_has_no_stale_status_text():
    readme = read('README.md')
    for phrase in ('There is no Rust', 'planned layout', '(draft)'):
        assert phrase not in readme


def test_the_architecture_has_four_mermaid_blocks():
    blocks = re.findall(r'^```mermaid$', read('docs/ARCHITECTURE.md'), flags=re.M)
    assert len(blocks) >= 4
