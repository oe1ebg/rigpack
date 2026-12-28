## Why

A prepared read learns the image size from an answer, but its gate still caps block reads at the static size. A block read past the size that the radio announced is admitted. Only a write-path frame can narrow a bound at run time today.

## What changes

- A machine can report `(bound, value)` after an answer it accepted (`Machine::take_answer_bound`, default none).
- The kit's prepared read reports its prepare size under the bound that `PreparedHooks::size_bound` names (default none). The toyclone prepared read names `image_length`.
- On a read path the session core rebuilds that session's gate from the pack's static session with the bound at the smaller of the bound in force and the value. It never raises or adds a bound and it lasts for one session.
- New requirement R10.22 in `transports-driver`, ADR 0054 (proposed), `docs/SAFETY.md` and `docs/PACKS.md`.
- No schema change. The write-path `announced` rule stays as it is.

## Impact

Safety path (R10, G3): the owner approved this change on 2026-12-27. The owner gave R10.22 because issue 483 takes R10.20 and R10.21.
