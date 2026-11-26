import { describe, expect, it } from 'vitest';
import type { RigpackDocument } from 'rigpack-js';
import { asRec, getPath, isRecord, looksLikeDocument, packOf, radioOf, sourceFormat } from '../../src/logic/doc.js';
import { DOC } from './support.js';

describe('doc', () => {
  it('reads paths', () => {
    const root = { a: { b: [{ c: 1 }] } };
    expect(getPath(root, 'a.b.0.c')).toBe(1);
    expect(getPath(root, '')).toBe(root);
    expect(getPath(root, 'a.x.y')).toBeUndefined();
    expect(getPath(root, 'a.b.z')).toBeUndefined();
    expect(getPath(5, 'a')).toBeUndefined();
    expect(isRecord([])).toBe(false);
    expect(asRec(DOC)['pack']).toBe('madeup');
  });

  it('reads the facts of a document', () => {
    expect(packOf(DOC)).toBe('madeup');
    expect(radioOf(DOC)).toBe('Made Up 1');
    expect(sourceFormat(DOC)).toBe('madeup_img');
    const bare = {} as unknown as RigpackDocument;
    expect(packOf(bare)).toBeUndefined();
    expect(radioOf(bare)).toBeUndefined();
    expect(sourceFormat(bare)).toBeUndefined();
    expect(looksLikeDocument(DOC)).toBe(true);
    expect(looksLikeDocument('radio')).toBe(false);
  });
});
