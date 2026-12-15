// The files of the end-to-end test: the base image, its findings sidecar and the expected case, read in Node from the shared
// conformance corpus. Paths are relative to this file.
import { readFileSync, readdirSync } from 'node:fs';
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

/** The recorded sessions of a driver scenario (in file order) and the image its first session names, from the shared corpus. */
export function scenarioOf(pack: Pack, scenario: string): { sessions: unknown[]; image: Uint8Array } {
  const { jsonOf, bytesOf } = corpusOf(pack);
  const dir = path.join(corpus, pack, 'driver', scenario);
  const names = readdirSync(dir)
    .filter((n) => n.endsWith('.json'))
    .sort();
  const sessions = names.map((n) => jsonOf<Record<string, unknown>>('driver', scenario, n));
  const meta = (sessions[0]?.['driver'] ?? {}) as { image?: string; write_image?: string };
  const image = meta.image ?? meta.write_image ?? '';
  // the corpus path names the pack folder first
  return { sessions, image: bytesOf(...image.split('/').slice(1)) };
}
