## ADDED Requirements

### Requirement: R10.22 An accepted answer narrows a read-path session bound
On a read path, when the machine reports that an answer it accepted announces a value for a named session bound, the session core SHALL rebuild the gate of that session from the pack's static session with that bound set to the smaller of the bound in force and the value, and SHALL gate every later frame of the session, the rest of the same batch included, with it. An answer SHALL never raise or add a bound: a larger value leaves the bound in force and the session goes on, a bound that the static session lacks is not added, and a second value only narrows. The narrowing SHALL last for one read session and SHALL keep the target, the opt-ins, the subscriptions and the per-run secret marker of that session. The pack's compiled code alone names the bound (`PreparedHooks::size_bound`, default none), and the write-path `announced` rule stays as it is. See docs/SAFETY.md and ADR 0054.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/tests/driver.rs, packs/toyclone/src/tests.rs, crates/rigpack-io/tests/integration/answer_bound.rs, crates/rigpack-io/tests/integration/prepared_read.rs

#### Scenario: An answer narrows the bound
- **WHEN** a read session with the static bound N receives an accepted answer that announces M below N, and a block read that ends beyond M follows
- **THEN** the session ends with `gate-refused` (`BoundExceeded` on that bound) and the frame is not sent, while a block read that ends at M is sent

#### Scenario: An answer never widens a bound
- **WHEN** an accepted answer announces a value above the bound in force, or names a bound that the static session lacks
- **THEN** the gate admits and refuses the same frames as before and the session goes on

#### Scenario: A second announcement only narrows
- **WHEN** a second answer announces a larger value than the first
- **THEN** the bound stays at the first value

#### Scenario: The narrowing lasts for one session
- **WHEN** a session narrowed a bound and the next read session of the run starts
- **THEN** the next session runs behind the pack's static session, and an unlocking session still admits its re-lock frame after a narrowing

#### Scenario: The prepared read reports its size
- **WHEN** the hooks of a prepared read name a bound and the prepare answer is accepted
- **THEN** the machine reports the size under that bound once; with no bound named, or with a refused answer or a size outside the limits, it reports nothing

#### Scenario: The write path is unchanged
- **WHEN** a write-path machine reports an answer bound
- **THEN** the write gate admits the same frames as before, and only the pack's `announced` hook narrows a write-path bound
