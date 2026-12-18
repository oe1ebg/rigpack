# What a product supplies to the UI

Status: describes `rigpack-ui` (SPEC R15, ADR 0043). A product installs `rigpack-ui` as a git dependency at one kit commit (ADR 0036,
`docs/DEVELOPMENT.md`) and starts it with `mount`. The kit holds no radio fact: the examples use the synthetic pack toyclone.

```ts
import { mount } from 'rigpack-ui';
mount({ target, api, platform, shell: 'advanced', navigation, views, header, host, tasks, labels, scheme, density });
```

## The parts

| Part | Option | What it is |
| --- | --- | --- |
| API object | `api` | The functions of rigpack-js that the UI uses (`RigpackApi`): the file functions, the edit functions, `radios`, `identify`, `read` and the optional `write`. The product imports rigpack-js and hands them in. The UI never loads rigpack-js. |
| Platform | `platform` | `openFile`, `saveFile`, `requestTransport` and the optional `backup` and `requestBackup`. How the host reaches files, ports and folders. |
| Host storage | `host` | The optional `HostStorage`: recent files (`listRecent`, `openRecent`, `recordRecent`, `clearRecent`) and preferences (`getPreference`, `setPreference`). Without it nothing is stored. |
| Tasks | `tasks` | The guided tasks of the simplified shell (`TaskDefinition`: `id`, `title`, optional `intro`, `steps`). |
| Labels | `labels` | The product's words for the kit's entries and the shell switch (`ShellLabels`). |
| Header | `header` | A Svelte snippet for the named `header` layout slot of the shells. |
| Theme | `scheme`, `density`, CSS | A product themes the kit through the `--rp-` tokens only (`rigpack-ui/tokens.css`), never by styling a kit class. |
| Navigation | `navigation` | Product entries of the advanced shell (below). |
| Views | `views` | Product views of the advanced shell (below). |

`shell` is `'app'`, `'advanced'` or `'simplified'`. Without it the stored shell of `host` starts, and without one the `App`.
`mount` returns the session.

## Theme through tokens

A second theme is a stylesheet that redeclares `--rp-` properties under a selector of the product's own:

```css
:root[data-rp-theme='product'] {
  --rp-color-accent: #7a2e8c;
  --rp-color-accent-text: #ffffff;
}
```

## Navigation entries

`navigation` is a read-only array of entries. Each entry has an `id`, a `label` and exactly one of:

- `list`: a list key of the document. The entry opens that list in the grid, as a derived list entry does.
- `view`: the `id` of a product view from `views`.

The type refuses an entry with both or neither.

Rules:

- The advanced shell shows the entries in the given order, in the place of the list entries that it derives from the document,
  with the product's labels. The kit sections (Findings, Overview, Settings, Bytes, Diff, Export / import, Read, and Write when
  the API object has `write`) stay in their places.
- A list entry whose list is not in the open document is left out.
- Without `navigation` the shell shows one entry per list of the document, named by the list key.
- The simplified shell and the `App` ignore `navigation`.

## Product views

`views` is a read-only array of `ProductView`:

| Member | Meaning |
| --- | --- |
| `id` | Unique among the views. It lives in a name space of its own in the shared UI state: it never collides with a kit view such as `settings`. |
| `label` | The text of the entry. It is not empty. |
| `component` | A Svelte component that takes the props `ProductViewProps`. |
| `needsDocument` | `true`: the entry is disabled while no document is open, and the welcome panel shows in its place when the document is closed. `false`: the view renders without a document. |

The shell renders the component in the workspace and passes `session`, `api` and `platform`: the same objects that `mount`
got (the platform may be wrapped when a `host` records opened files). A view changes the document **only through the session's
edit functions** (`setChannel`, `setSetting`, `addChannel` and the others). Its edits then go into the one undo history, and the
Undo and Redo of the shell cover them. A view never calls the API object's edit functions itself and keeps no copy of the
document.

A view that no navigation entry names is listed after the list entries, with its own label.

The selected product view is part of the shared UI state. A switch to the simplified shell and back shows the same view again
and keeps the edits and the undo history. The simplified shell and the `App` show no product entry or view.

`mount` checks the options before it mounts anything. It throws an `Error` that names the offending id when two entries or two
views share an id, when an entry names a view that is not in `views`, when an entry has both or neither of `list` and `view`,
or when a view has no component or an empty label.

## Example over toyclone

```svelte
<!-- ProductNotes.svelte -->
<script lang="ts">
  import type { ProductViewProps } from 'rigpack-ui';
  let { session }: ProductViewProps = $props();
</script>

<h2>Notes</h2>
<button type="button" onclick={() => session.setChannel('tc.channels', 1, { name: 'Edit 1' })}>Rename slot 1</button>
```

```ts
import { mount } from 'rigpack-ui';
import type { NavigationEntry, ProductView } from 'rigpack-ui';
import ProductNotes from './ProductNotes.svelte';

const views: ProductView[] = [{ id: 'notes', label: 'Notes', component: ProductNotes, needsDocument: true }];
const navigation: NavigationEntry[] = [
  { id: 'channels', label: 'Channel table', list: 'tc.channels' },
  { id: 'notes', label: 'Notes', view: 'notes' },
];
mount({ target, api, platform, shell: 'advanced', navigation, views });
```

## A product's own Svelte tools

The installed `rigpack-ui` has no dev tools. A product with a Svelte shell lists `svelte-check`, `typescript`, `vite` and
`@sveltejs/vite-plugin-svelte` as its own dev tools, at the versions of the kit's `packages/rigpack-ui`. The product test of
rigpack-js (`packages/rigpack-js/tests/integration/product.test.ts`) type-checks and builds such a shell over toyclone.

## What a product had to work around

Each product's kit finding adds a row: what the product needed, what it did instead, and the issue that asks the kit for it.

| Product | What the kit lacked | The workaround | Issue |
| --- | --- | --- | --- |
