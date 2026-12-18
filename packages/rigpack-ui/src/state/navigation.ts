// Product navigation entries and product views of the advanced shell (SPEC R15, ADR 0043 decisions 2 and 3). Plain types and
// pure functions, free of Svelte: a view's component is only a value, typed by the shape of a component function.
import type { Platform, RigpackApi } from '../logic/platform.js';
import type { Session } from '../logic/session.js';

/** The props that the shell passes to the component of a product view. */
export interface ProductViewProps {
  /** The one session: a view changes the document only through its edit functions, so Undo and Redo cover the edits. */
  session: Session;
  api: RigpackApi;
  platform: Platform;
}

/**
 * A component of a product view: a Svelte 5 component function that takes the props `ProductViewProps`. A component with other
 * props does not fit this type.
 */
export type ProductViewComponent = (internals: never, props: ProductViewProps) => unknown;

/** A view of the product, shown in the workspace of the advanced shell. */
export interface ProductView {
  /** Unique among the product views; it cannot collide with a kit view. */
  readonly id: string;
  readonly label: string;
  readonly component: ProductViewComponent;
  /** `true`: the entry is disabled, and the welcome panel shows, while no document is open. */
  readonly needsDocument: boolean;
}

interface EntryBase {
  readonly id: string;
  readonly label: string;
}

/** An entry that opens a list of the document. */
export interface ListEntry extends EntryBase {
  /** A list key of the document. */
  readonly list: string;
  readonly view?: never;
}

/** An entry that opens a product view. */
export interface ViewEntry extends EntryBase {
  /** The id of a product view from `views`. */
  readonly view: string;
  readonly list?: never;
}

/** A navigation entry of the product: exactly one of `list` and `view`. */
export type NavigationEntry = ListEntry | ViewEntry;

/** One item of the section navigation, as the shell shows it. */
export interface NavItem {
  id: string;
  /** A kit view id, `list`, or `product` for a product view. */
  view: string;
  list?: string;
  product?: string;
  label: string;
  needsFile: boolean;
}

/** The checks of mount: an Error that names the offending id, thrown before anything is mounted. */
export function checkProductOptions(navigation: readonly NavigationEntry[] | undefined, views: readonly ProductView[] | undefined): void {
  const viewIds = new Set<string>();
  for (const v of views ?? []) {
    if (!v.component) throw new Error(`the product view "${v.id}" has no component`);
    if (typeof v.label !== 'string' || v.label.trim() === '') throw new Error(`the product view "${v.id}" has an empty label`);
    if (viewIds.has(v.id)) throw new Error(`two product views have the id "${v.id}"`);
    viewIds.add(v.id);
  }
  const entryIds = new Set<string>();
  for (const e of navigation ?? []) {
    if (entryIds.has(e.id)) throw new Error(`two navigation entries have the id "${e.id}"`);
    entryIds.add(e.id);
    const hasList = typeof e.list === 'string';
    const hasView = typeof e.view === 'string';
    if (hasList === hasView) throw new Error(`the navigation entry "${e.id}" needs exactly one of list and view`);
    if (hasView && !viewIds.has(e.view as string)) throw new Error(`the navigation entry "${e.id}" names the view "${String(e.view)}", which is not in views`);
  }
}

/**
 * The navigation of the advanced shell: the kit sections stay in their places. Product entries replace the derived list
 * entries in the same place; a list entry of a list that the document does not have is left out; a view that no entry names
 * follows the list entries. Without product options the result is the kit's own navigation.
 */
export function buildNavigation(input: {
  lists: readonly { list: string }[];
  hasDocument: boolean;
  navigation?: readonly NavigationEntry[] | undefined;
  views?: readonly ProductView[] | undefined;
  writer: boolean;
}): NavItem[] {
  const { lists, hasDocument, navigation, views = [], writer } = input;
  const viewOf = (id: string): ProductView | undefined => views.find((v) => v.id === id);
  const productItem = (id: string, label: string, view: ProductView): NavItem => ({
    id,
    view: 'product',
    product: view.id,
    label,
    needsFile: view.needsDocument,
  });
  let middle: NavItem[];
  if (navigation === undefined || navigation.length === 0) {
    middle = lists.map((l): NavItem => ({ id: `list:${l.list}`, view: 'list', list: l.list, label: l.list, needsFile: true }));
  } else {
    middle = [];
    for (const e of navigation) {
      if (typeof e.list === 'string') {
        if (lists.some((l) => l.list === e.list)) middle.push({ id: `list:${e.list}`, view: 'list', list: e.list, label: e.label, needsFile: true });
      } else {
        const v = viewOf(e.view as string);
        if (v) middle.push(productItem(`product:${e.id}`, e.label, v));
      }
    }
  }
  const named = new Set((navigation ?? []).flatMap((e) => (typeof e.view === 'string' ? [e.view] : [])));
  for (const v of views) if (!named.has(v.id)) middle.push(productItem(`product:${v.id}`, v.label, v));
  const hasList = middle.some((m) => m.view === 'list');
  return [
    { id: 'findings', view: 'findings', label: 'Findings', needsFile: true },
    { id: 'overview', view: 'overview', label: 'Overview', needsFile: true },
    ...middle,
    // a document without lists, or with lists that cannot be read, still has a place that says so
    ...(hasDocument && lists.length === 0 && !hasList && (navigation === undefined || navigation.length === 0)
      ? [{ id: 'list:', view: 'list', label: 'Lists', needsFile: true } satisfies NavItem]
      : []),
    { id: 'settings', view: 'settings', label: 'Settings', needsFile: true },
    { id: 'bytes', view: 'bytes', label: 'Bytes', needsFile: true },
    { id: 'diff', view: 'diff', label: 'Diff', needsFile: true },
    { id: 'export', view: 'export', label: 'Export / import', needsFile: true },
    { id: 'radio', view: 'radio', label: 'Read', needsFile: false },
    ...(writer ? [{ id: 'write', view: 'write', label: 'Write', needsFile: true } satisfies NavItem] : []),
  ];
}
