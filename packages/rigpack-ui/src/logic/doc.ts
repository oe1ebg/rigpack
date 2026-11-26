// Helpers for radio documents: plain data (the types are generated from spec/schema/document.schema.json by rigpack-js). The
// UI reads documents with these helpers and changes them only through the edit functions of the API object: it never
// changes a document itself.
import type { RigpackDocument } from 'rigpack-js';

export type Rec = Record<string, unknown>;

export function isRecord(v: unknown): v is Rec {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

export function asRec(doc: RigpackDocument): Rec {
  return doc as unknown as Rec;
}

/** The value at a dotted path (`a.b.c`), or `undefined` when a step is missing. Numeric steps index arrays. */
export function getPath(root: unknown, path: string): unknown {
  let cur: unknown = root;
  if (path === '') return cur;
  for (const step of path.split('.')) {
    if (Array.isArray(cur)) {
      const i = Number(step);
      if (!Number.isInteger(i)) return undefined;
      cur = cur[i];
    } else if (isRecord(cur)) {
      cur = cur[step];
    } else {
      return undefined;
    }
  }
  return cur;
}

/** The pack id a document names (`pack`), or `undefined` when it has none. */
export function packOf(doc: RigpackDocument): string | undefined {
  const pack = asRec(doc)['pack'];
  return typeof pack === 'string' ? pack : undefined;
}

/** The radio a document names (`radio`), as its pack spells it. */
export function radioOf(doc: RigpackDocument): string | undefined {
  const radio = asRec(doc)['radio'];
  return typeof radio === 'string' ? radio : undefined;
}

/** Whether a value is a radio document: an object with a top-level `radio` key. */
export function looksLikeDocument(v: unknown): v is RigpackDocument {
  return isRecord(v) && typeof v['radio'] === 'string';
}

/** The format key a document was read from (`source.format`), when it has one. */
export function sourceFormat(doc: RigpackDocument): string | undefined {
  const source = asRec(doc)['source'];
  if (isRecord(source) && typeof source['format'] === 'string') return source['format'];
  return undefined;
}
