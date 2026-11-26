import { describe, expect, it } from 'vitest';
import { bytesLookLikeText, documentName, editedName, extensionOf, stemOf } from '../../src/logic/fileNames.js';

describe('fileNames', () => {
  it('splits a name', () => {
    expect(stemOf('dir/radio.bin')).toBe('radio');
    expect(stemOf('.hidden')).toBe('.hidden');
    expect(extensionOf('a\\radio.bin')).toBe('.bin');
    expect(extensionOf('radio')).toBe('');
  });

  it('names documents', () => {
    expect(documentName('radio.bin', 'json')).toBe('radio.json');
    expect(documentName('radio.bin', 'yaml')).toBe('radio.yaml');
  });

  it('never suggests the name of the original for an edited file', () => {
    for (const name of ['radio.bin', 'radio', 'radio.edited.bin', 'a.edited', '', '.x', 'r.edited.edited.bin']) {
      expect(editedName(name)).not.toBe(name);
    }
    expect(editedName('radio.bin')).toBe('radio.edited.bin');
  });

  it('tells text from binary', () => {
    expect(bytesLookLikeText(new TextEncoder().encode('radio: x\n'))).toBe(true);
    expect(bytesLookLikeText(new Uint8Array([65, 0, 66]))).toBe(false);
    expect(bytesLookLikeText(new Uint8Array(0))).toBe(false);
  });
});
