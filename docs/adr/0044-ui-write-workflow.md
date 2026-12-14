# 0044. Safety decision for a radio write started from the UI

**Status:** accepted (owner, 2026-12-14), with the owner choices below; it supersedes in part ADR 0030 section 5 (the K4 write exclusion) and ADR 0043 decision 6 (the sentence "no write control")
**Date:** 2026-12-14

## Context

ADR 0030 section 5 keeps write out of the K4 UI. It says that a later ADR may add a write panel and that this ADR
must keep four conditions and needs the owner's approval. ADR 0043 decision 6 repeats the four conditions, keeps
the API object of the UI free of write, restore, live get and live set, and proposes no write control in either
shell. SPEC R15 says that no control changes a radio until a write-safety ADR exists.

This ADR is that safety ADR. It extends ADR 0030 section 5 and ADR 0043 decision 6. It supersedes parts of them
only on acceptance: the sentence "no write control" of ADR 0043 decision 6 and the K4 write exclusion of ADR 0030
section 5. Until the owner accepts it, nothing changes. The files of ADR 0030 and ADR 0043 are not edited.

The four conditions stay:

1. Dry run is the default.
2. An explicit live control and a typed confirmation are required.
3. The backup folder is required.
4. The driver's refusals are shown to the user.

What exists today: `rigpack-js` has `write` over the one session core of `rigpack-io` (ADR 0028). It has
`confirmVariant`, `allowUnverified`, `clone`, `allowSecretChange`, `operatorValues`, `hostName`, `adapterAddress`
and the per-run `secret` (ADR 0040). Dry run is its default, live is only the literal `true`, and a backup folder or
a granted handle is required for a live write. The driver (`docs/SAFETY.md`) refuses a live write without a backup
directory (`backup-dir-missing`), on an identity difference (`model-mismatch`, `size-mismatch`, `firmware-mismatch`),
on a failed policy (`policy-refused`) and on a gate refusal (`gate-refused`). It reads back and compares after the
write (`readback-mismatch`, `live-readback-mismatch`). This ADR adds no rule to the core. It decides how a UI may
use what is there.

## Decision drivers

- The core is the only authority for safety. A UI is a presentation layer (ADR 0030, ADR 0043).
- A write to a real radio can damage it. The cost of a wrong frame is higher than the cost of a missing button.
- The user must see what will happen before it happens, and what did happen after a failure.
- A stale plan, a double submission and a hidden retry are the typical UI faults. Each needs a named mechanism.
- A secret must not leave the run (ADR 0040).
- The 1.0 freeze (ADR 0041): a change to the binding API is additive and needs the owner's approval line.
- Both tiers of tests run against fake radios. CI never talks to a radio.

## Considered options

### A. No write control (as today)

- For: no new risk; nothing to build or test; the users write through a product app.
- Against: the UI shows a plan view of an edit but cannot finish it; each product builds its own write panel with its
  own, possibly weaker, confirmation flow.

### B. A disabled control with its reason

- For: the user sees that write exists and why it is off; no new code path to a radio.
- Against: a disabled control is dead UI; it needs the same text and test work as a live one and gives no function.
  It also invites the belief that disabled means safe (see decision 1).

### C. A write panel only in a product

- For: the owner of a radio family decides its own panel; the kit has no write UI to maintain.
- Against: every product repeats the safety flow, and the repeats drift. The kit cannot test the flow once for all.

### D. A kit write panel

D1. In the advanced shell only. D2. In the simplified shell only. D3. In both.

- For (D1): the advanced shell shows the plan, the diffs and the codes anyway; users there accept a confirmation
  with detail; one flow is tested once and reused by every product.
- Against (D1): users of the simplified shell must go elsewhere to finish a task.
- For (D2/D3): the simplified shell is the shell of the less experienced user, who gains most from a guided flow.
- Against (D2/D3): the less experienced user is also the one most exposed to a wrong live write; the simplified
  shell shows no codes and little detail, so the failure states of decision 6 are hard to show in full.

For the stale-plan check there are two options (decision 4): the UI compares plan digests, or the core refuses a live
run whose plan differs from an expected digest.

## Decision

Recommended: option D1. The kit has one write panel, in the advanced shell. The simplified shell gets no write
control in this step. A product may mount the panel through the same host interface. Options A, B and C are not
chosen: A and B leave the user without function, and C repeats the safety flow in every product.

### 1. The core is the only authority

The UI never builds, holds or sends a frame and holds no safety rule. A UI write calls only the `write` of
`rigpack-js` over the one session core, with the pack id taken from the registered entry (ADR 0028), never from the
user. The gate and the driver stay the only authority.

- No UI module checks identity, image size, firmware, folder or gate rules as a protection. Every decision comes from
  the core's result. The UI may show a hint before the call, but a hint is never a gate.
- A hidden or disabled button is not a protection. Every refusal must come from the core, also when a caller of the
  page calls `write` directly or the control is made visible by other means.
- This ADR adds no export that takes bytes to send, no second loop, and no raw protocol machine.
- Restore, live get and live set stay out of the UI. The API object of the UI gets one new key for the write
  workflow and no other write key.

### 2. The flow, in the core's order

1. **Dry run.** Every entry point starts a dry run. The live flag is not set. The dry run opens nothing and sends
   nothing (SAFETY.md, driver step 2).
2. **Plan view.** The UI shows the plan as the core returns it: identity, image size, backup, write and read-back
   sessions, the missing live preconditions.
3. **Live confirmation.** The live flag reaches the core only from this step. The user types a confirmation text
   that the UI names (for example the model name from the plan). The confirmation is single use and bound to the
   plan shown (decision 4).
4. **Backup folder.** The user picks a folder for the backup. The rules of ADR 0028 apply. In the browser it is a
   folder the user granted. In Node it is a directory. The origin-private file system, IndexedDB, a cache and a
   download are never a target. When the folder does not accept files, the core refuses (`backup-dir-missing`)
   before any frame is sent.
5. **Backup.** The core reads a full backup and stores it (`backup-io`, `backup-exists-different` on a failure).
6. **Identity checks.** The core compares model, image size and firmware, and then the policy and the gate
   (`model-mismatch`, `size-mismatch`, `firmware-mismatch`, `variant-confirmation-required`, `policy-refused`,
   `gate-refused`).
7. **Write.** The core sends the write session.
8. **Read-back.** The core reads the image back and compares (`readback-mismatch`, `live-readback-mismatch`).

The UI shows each step as the core reports it. It never reorders or skips a step and never reports a step the core
did not report.

### 3. Options that raise risk

`confirmVariant`, `allowUnverified`, `clone` and `operatorValues` are passed only when the user sets each one in
its own control with its own text. Each defaults to off or empty. `allowSecretChange` is decision 5.

### 4. Stale plan, double submission and retry

No stale plan is executed. The core reads the device again when the live run starts and repeats every check of
decision 2. The plan on screen is a preview, not a license.

A change of the document, the option set, the folder, the secret slot or the device (another identity or another
port) invalidates the confirmation. The UI drops the plan view, clears the typed confirmation and goes back to
idle. A new live run starts again from the dry run.

Double submission is ruled out by three mechanisms: one run per session object (the UI holds one run state and
refuses a second `write` call while it is not idle or terminal); the confirmation is used up at the start of the
run; the live control is locked while a run is active. A direct second call of `write` is a core matter: the core
has one session per link and refuses a second open.

Automatic retry is ruled out: a failed run ends. The UI has no retry control and no timer that starts a run. The
only way on is a new dry run.

Options for the stale-plan check:

- **S1. The UI compares digests.** The dry run's plan gets a digest in the UI from the plan text the core returned;
  the live run's plan is compared with it before the result is shown, and a difference is shown as stale.
  For: no change to the core or the binding API. Against: the comparison happens after the live run has started or
  ended; it detects a difference but does not prevent it, so it is a hint, not a protection.
- **S2. A core option refuses a live run whose plan differs from an expected digest.** The live call passes the
  digest of the plan the user confirmed (for example `expectedPlan`); the core builds its own plan, compares, and
  refuses before any frame is sent when it differs.
  For: the refusal comes from the core before a frame, which fits decision 1. Against: a new option in the binding
  API and in the core, which needs a plan digest defined and tested in the core.

**Recommendation: S2.** It keeps every refusal in the core. It needs an additive change of the binding API
(`binding_api.json`, `rigpack-wasm`, `rigpack-js`, and the types generated from the schema). Under the 1.0 freeze
(ADR 0041) this needs the owner's approval line before the delivery order may change the schema. S1 stays as a
display of the difference in the UI, in addition to S2, never in place of it. If the owner refuses the schema
change, the workflow ships with S1 only and the UI says that the check is a hint; in that case the core's repeat of
all checks at the start of the live run is the protection.

### 5. Secrets (ADR 0040)

The user enters the per-run secret in a field for that run only. The field has no autofill, no copy of the value
into the page, and shows no value after the run starts. The UI hands the secret to the core as the `secret` option
of `write` and as nothing else. It is never stored in UI state beyond the field, in history, settings, local or
session storage, logs, errors, the plan view, a diff, a screenshot or a test report. The UI clears the field and its
reference when the run ends, in every end state, and when the user leaves the panel.

`allowSecretChange` is off by default. It needs its own control with its own typed confirmation, separate from the
live confirmation. A secret in a document shows as a placeholder, as ADR 0043 decision 6 requires.

The errors `secret-missing` and `secret-invalid` show only the slot and the declared range. The error
`secret-differs` names the secret view, offset, size and layout region. None of them shows a byte value or the
length of a value. The UI shows the core's text and adds no value of its own.

### 6. States and failures

States: idle, dry run, plan shown, confirming, running, done, and the failure states below. Every failure state
shows the driver code, says whether any write frame was sent, names the stored backup where one exists, and offers
no retry other than a new dry run.

| State | Case | Driver code or codes | Radio may have changed | Backup |
| --- | --- | --- | --- | --- |
| idle | no run | none | no | none |
| dry run | dry run active | none | no (nothing is opened) | none |
| plan shown | the core returned a plan | none | no | none |
| confirming | the user types the confirmation | none | no | none |
| running | live run active | none until it ends | yes, from the first write frame | stored before the first write frame |
| done | write and read-back matched | none | yes, as intended | stored; path shown |
| failed: disconnect | a transport ended | `write-disconnected`, `send-after-disconnect`, `io` | before the write: no; during the write: yes, the state is unknown | stored; path shown |
| failed: backup | no usable folder, a store failure or a different file in place | `backup-dir-missing`, `backup-io`, `backup-exists-different` | no, no write frame was sent | none, or the existing file named |
| failed: identity | model, image size or firmware differs | `model-mismatch`, `size-mismatch`, `firmware-mismatch`, `variant-confirmation-required` | no, no write frame was sent | none (read, not saved) |
| failed: refusal | the gate or the policy refused | `gate-refused`, `policy-refused` | no for a refusal before the write; the core says so | stored where it exists |
| failed: read-back | the read-back differs | `readback-mismatch`, `live-readback-mismatch` | yes, the write was sent | stored; path shown |
| failed: secret input | secret missing or invalid | `secret-missing`, `secret-invalid` | no, before any line opens | none |
| failed: secret differs | the secret in the image differs from the radio's | `secret-differs` | no, no write frame was sent; the backup session was opened and read | none (read, not saved) |

The "radio may have changed" text comes from the core's result and its error, not from the UI's guess. When the
core does not say, the UI says "unknown" and names the stored backup.

### 7. Delivery and tests

The workflow is a later order. It starts only after the owner accepts this ADR. That order:

- has tests in both tiers (unit next to the code, integration marked) against the conformance fake radios, and a
  Chromium end-to-end case over the harness page and the fake radio;
- adds one refusal test for every precondition:

| Precondition | Refusal test |
| --- | --- |
| no live confirmation | a live call without the confirmation never reaches `write` with the live flag |
| stale plan | a changed document, option, folder or device after the dry run invalidates the confirmation; with S2 the core refuses a different digest before any frame |
| double submission | a second start during a run is refused; the control is locked |
| no usable folder | `backup-dir-missing`, no frame sent |
| store failure | `backup-io`, no frame sent |
| identity mismatch | `model-mismatch`, `size-mismatch`, `firmware-mismatch` each shown with its code |
| gate refusal | `gate-refused` and `policy-refused` shown with their codes |
| disconnect | `write-disconnected` shown; state "unknown" and the backup named |
| read-back difference | `readback-mismatch` shown; the backup named |
| missing secret | `secret-missing` shown with slot and range only; the value appears in no output |

- uses only the synthetic packs `toyclone` and `toypacket`;
- adds no runtime dependency without the owner's approval;
- runs no live session against a real radio without the owner's go;
- updates `docs/SAFETY.md` and SPEC R15 in the same order, after acceptance. This ADR changes neither.

## Consequences

- On acceptance the UI can finish an edit with a write, with one tested flow for every product, and the kit holds no
  radio fact.
- The cost: a write panel with ten refusal tests and a Chromium case, and one more surface to keep in step with
  the driver's codes.
- A new code of the driver needs a row in the state table, or the UI shows it as an unnamed failure with the code
  text. The UI never hides an unknown code.
- The core stays the only authority. A page that calls `write` directly gets the same refusals as the panel.
- Open owner choices:
  1. Which shells get the control: the recommendation is the advanced shell only (D1).
  2. The stale-plan check: S2 (a binding-API option, an additive change under the freeze and an approval line) or
     S1 only.
  3. The text of the typed confirmation (model name, or a fixed word).
  4. Whether `confirmVariant`, `allowUnverified` and `clone` appear in the kit panel or stay with products.
  5. Whether the delivery order may start before the S2 schema change is approved (the workflow then ships with S1).
- Not decided here: restore, live get and live set in the UI. They stay out.

## Owner choices at acceptance (2026-12-14)

The owner accepted the recommendation on each open choice:

1. Shells: D1. The kit write panel is in the advanced shell only. The simplified shell has no write control.
2. Stale plan: S2. The core refuses a live run whose plan differs from the expected digest. The owner approves the
   additive binding-API option under the 1.0 freeze in principle; the approval line goes into the frozen record in
   the commit that builds it.
3. Typed confirmation: the model name of the radio, as the core reports it.
4. `confirmVariant`, `allowUnverified` and `clone` stay with the products. The kit panel has no control for them
   and never passes them. This narrows decision 3 for the kit panel.
5. The workflow order may start before the S2 change lands. It ships with S1 then, and S2 replaces S1 when the core
   option exists.
