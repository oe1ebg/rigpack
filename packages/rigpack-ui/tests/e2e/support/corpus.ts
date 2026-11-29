// The files of the end-to-end test: the base image, its findings sidecar and the expected case, read in Node from the shared
// conformance corpus. Paths are relative to this file.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const corpus = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../../conformance');

export interface UiE2eCase {
  name: string;
  base: string;
  edits: Array<
    | { fn: 'channels_set'; list: string; slot: number; values: Record<string, unknown> }
    | { fn: 'settings_set'; setting: string; value: unknown }
  >;
  outcome: { image: string; document: string };
  /** What the page must show for the dependency rules (schema 0.1.12); absent for a case without rules. */
  dependencies?: {
    disabled_before: string[];
    disabled_after: string[];
    effects_shown: Array<{ target: string; action: string; cause: string }>;
  };
}

export type Pack = 'toyclone' | 'toypacket';

/** The files and cases of one pack of the corpus. */
export function corpusOf(pack: Pack): {
  bytesOf: (...parts: string[]) => Uint8Array;
  jsonOf: <T = unknown>(...parts: string[]) => T;
  caseOf: (name: string) => UiE2eCase;
} {
  const dir = path.join(corpus, pack);
  const bytesOf = (...parts: string[]): Uint8Array => new Uint8Array(readFileSync(path.join(dir, ...parts)));
  const jsonOf = <T = unknown>(...parts: string[]): T => JSON.parse(readFileSync(path.join(dir, ...parts), 'utf-8')) as T;
  return { bytesOf, jsonOf, caseOf: (name) => jsonOf<UiE2eCase>('ui_e2e', `${name}.json`) };
}

const toyclone = corpusOf('toyclone');
export const bytesOf = toyclone.bytesOf;
export const jsonOf = toyclone.jsonOf;
export const caseOf = toyclone.caseOf;
