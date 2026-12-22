# Answers to common questions

Check an answer against the CLI's own help (`openspec <command> --help`) before you rely on a flag.

## Where things live

- `openspec/specs/<capability>/spec.md`: how the system behaves today, as requirements with scenarios.
- `openspec/changes/<name>/`: one planned change. Usually `proposal.md`, `specs/` (the spec updates), `design.md` (optional), and `tasks.md`.
- `openspec/changes/archive/`: finished changes.
- `openspec/config.yaml`: the project's schema, workflow guidance, and linked presets.

## Checking things

- What is in progress: `just reqs list`. The specs: `just reqs list --specs`.
- Where one change stands: `just reqs status --change "<name>"`.
- Read a change or a spec: `just reqs show "<name>"`.
- Check the files are well formed: `just reqs validate "<name>"`, or `just reqs validate --all`.
- A dashboard of everything: `just reqs view`.

## Setting things up

- Set up a project, or add an agent to it: `just reqs init`.
- Choose which skills are installed: `just reqs config profile`, then `just reqs update` in each project.
- Refresh the skills after upgrading OpenSpec: `just reqs update`.
- See or change the artifact workflow: `just reqs schemas` lists the schemas, `just reqs templates` shows where each artifact's template comes from.
- Use the same setup in several projects: share it as a preset.

### Set up checks and actions

Configure `lifecycle` in the project's `openspec/config.yaml`, or in the selected store's config. Define each action under `actions` with `instructions` and an optional `title` and `description`. Under `triggers`, add `on`, `action` (the action ID), and `mode`.

Choose `on` based on when the user wants the action to run. Use `change.create.before` or `change.create.completed` for creation, `change.apply.before` or `change.apply.completed` for implementation, and `change.archive.before` or `change.archive.completed` for archiving. Create completes before the first planning artifact. Use `auto` to run the action automatically or `suggest` to ask first.

Preserve existing actions and triggers. Confirm the proposed configuration with the user before editing. Validate it with `just reqs lifecycle actions`, adding `--store <id>` for a selected store.

## Stores

A store is a separate OpenSpec repository registered on this machine, for specs that live outside the code. `just reqs store --help` lists its commands. Most commands accept `--store <id>` to work in a store instead of this project.

## Something is wrong

- Run `just reqs doctor` and read what it reports.
- To tell the maintainers, use `just reqs feedback "<message>"`, after the user approves the message.
