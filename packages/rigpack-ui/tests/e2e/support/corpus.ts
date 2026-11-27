// The files of the end-to-end test: the base image, its findings sidecar and the expected case, read in Node from the shared
// conformance corpus. Paths are relative to this file.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const conformance = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../../conformance/toyclone');

export interface UiE2eCase {
  name: string;
  base: string;
  edits: Array<
    | { fn: 'channels_set'; list: string; slot: number; values: Record<string, unknown> }
    | { fn: 'settings_set'; setting: string; value: unknown }
  >;
  outcome: { image: string; document: string };
}

export const bytesOf = (...parts: string[]): Uint8Array => new Uint8Array(readFileSync(path.join(conformance, ...parts)));
export const jsonOf = <T = unknown>(...parts: string[]): T => JSON.parse(readFileSync(path.join(conformance, ...parts), 'utf-8')) as T;

export const caseOf = (name: string): UiE2eCase => jsonOf<UiE2eCase>('ui_e2e', `${name}.json`);
