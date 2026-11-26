// Suggested names for what the UI saves. The names are suggestions: the host's save dialog lets the user change them.

export function stemOf(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(0, dot) : base;
}

export function extensionOf(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  const dot = base.lastIndexOf('.');
  return dot > 0 ? base.slice(dot) : '';
}

/** `radio.bin` -> `radio.json`. */
export function documentName(name: string, kind: 'json' | 'yaml'): string {
  return `${stemOf(name)}.${kind === 'json' ? 'json' : 'yaml'}`;
}

/** `radio.bin` -> `radio.edited.bin`: an edited file never suggests the name of the original. */
export function editedName(name: string): string {
  return `${stemOf(name)}.edited${extensionOf(name)}`;
}

export function bytesLookLikeText(bytes: Uint8Array): boolean {
  const n = Math.min(bytes.length, 512);
  if (n === 0) return false;
  for (let i = 0; i < n; i++) {
    const b = bytes[i] ?? 0;
    if (b === 0 || (b < 0x20 && b !== 0x09 && b !== 0x0a && b !== 0x0d)) return false;
  }
  return true;
}
