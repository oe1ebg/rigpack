# 42. Oracle use through the factory

**Status:** proposed
**Date:** 2026-12-13

## Context

[ADR 0009](0009-oracles-for-design-and-checks.md) lets the coordinator consult the owner's private reference material (the oracles) by hand, keeps the row-to-oracle mapping in the git-ignored `.local/` brief, and has the coordinator run the oracle check at the end of every milestone. Since then, the factory has grown flows that consult the oracles itself: the oracle desk of a delivery run, the per-oracle capability-matrix checks of the factory descriptor, and private analysis runs in each oracle's own repository. Doing the same work by hand next to these flows is slow, hard to repeat and leaves no trail. A mapping that lives only in `.local/` is not versioned, and it is lost with the machine.

The rules of ADR 0009 are not in question: consulted, never referenced; the combined deny lists; no radio facts in rigpack.

## Decision drivers

- The oracles stay private. Nothing from them may enter a tracked file of rigpack, except generic results in rigpack's own words.
- Consulting must be repeatable and leave a trail that does not name the source.
- A leak must be caught by a deterministic filter, not by care alone.
- Private inventories belong with the private material.

## Considered options

1. Keep ADR 0009 as it is: the coordinator consults by hand, the mapping stays in `.local/`.
2. Consult through the factory flows. The mapping and the private inventories move to the oracle repositories. The rules of ADR 0009 stay.

## Decision

Option 2, decided by the owner on 2026-12-13. This ADR replaces ADR 0009 in part: who consults the oracles, where the row-to-oracle mapping and the private inventories live, and how the milestone oracle check runs. The rest of ADR 0009 stays: consulted, never referenced; `RIGPACK_DENY_LIST` combines the deny lists of each oracle, and the pre-commit hook and CI apply it to every commit; rigpack holds no radio facts.

1. **The factory flows consult the oracles.**
   - (a) The oracle desk of a delivery run. A desk agent answers with data and protocol facts only. A deterministic leak filter withholds an answer that breaks the rules. The specification of the run reports "Oracle answers used: N, withheld by the leak filter: M".
   - (b) The per-oracle capability-matrix checks that the factory descriptor declares. The oracle location comes from an environment variable and lies outside the rigpack tree.
   - (c) Private survey analysis runs in each oracle's own repository.

   The coordinator may still consult by hand where no flow fits, under the same rules, and records that in `SPEC.notes.md`.
2. **The mapping and the private inventories live in the oracle repositories, not in `.local/`.** This covers the row-to-oracle mapping and the inventories of an analysis run (its graded C/E/? hypotheses and notes). Only generic results enter rigpack, through a delivery run and its oracle desk. `.local/` keeps only the oracle locations and the deny-list environment (and the extra data signatures that it already holds).
3. **The boundary stays.** Never run uv, python, git or a build inside an oracle tree, in any rigpack run or session. An analysis run that belongs to an oracle repository works in its own worktree of that repository and writes nothing into rigpack.
4. **The milestone oracle check** at the end of a milestone is the factory's oracle checks plus, where needed, an analysis run for each oracle. The result goes into `SPEC.notes.md` as pass/fail counts, without naming the source.
5. **Known gap.** Analysis runs cannot yet ask how existing programming software is organised: navigation, editing style, bulk operations, and the read and write workflow from the user's view. A factory issue for this is requested. Until it is done, that part of a survey is not done, and UI workstream issue #347 waits for it.

## Consequences

- Good: oracle use is repeatable, filtered and counted, and the mapping is versioned with the private material.
- Good: the coordinator's milestone work shrinks to reading the check results.
- Bad: rigpack depends on the factory for the oracle check. Without the factory, only the by-hand route is left, and it is logged.
- Bad: moving the existing private mapping out of `.local/` is work for the analysis runs. This ADR does not do it.
- Follow-ups: the factory issue for the gap in decision 5; SPEC R19, its context paragraph, its constraint line and its milestone verification; `AGENTS.md` "Data policy and oracles".
