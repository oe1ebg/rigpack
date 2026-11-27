// Files for the data-free unit tier: made up here from zeros and a few bytes, never read from conformance/. The sizes are
// those of the synthetic toyclone pack's layout `a` (an image of 1734 bytes, a container of 1948).
export const IMAGE_SIZE = 1734;
export const CONTAINER_SIZE = 1948;

const text = (s: string): number[] => [...s].map((c) => c.charCodeAt(0));

/** An image that is zero except for the magic, the model code and the firmware string. */
export function blankImage(): Uint8Array {
  const b = new Uint8Array(IMAGE_SIZE);
  b.set(text('TCIM'), 0);
  b.set(text('TC1A'), 4);
  b.set(text('1.00    '), 8);
  return b;
}

/** Fix the checksum of a container: the 16-bit little-endian sum of every byte before it. */
export function fixChecksum(c: Uint8Array): void {
  let sum = 0;
  for (let i = 0; i < c.length - 2; i += 1) sum = (sum + (c[i] ?? 0)) & 0xffff;
  c[c.length - 2] = sum & 0xff;
  c[c.length - 1] = sum >> 8;
}

/** A container around the blank image, with a good checksum. */
export function blankContainer(): Uint8Array {
  const c = new Uint8Array(CONTAINER_SIZE);
  c.set(text('TOYC'), 0);
  c[4] = 1;
  c.set(text('TC1A'), 6);
  c.set(text('TCW 2.1.0 '), 10);
  // the container info: the load length is the size of the image (u16 little-endian), the state is new_file (2)
  c[20] = IMAGE_SIZE & 0xff;
  c[21] = IMAGE_SIZE >> 8;
  c[24] = 2;
  c.set(blankImage(), 212);
  fixChecksum(c);
  return c;
}

/** An image with one finding: slot 0 used, with the placeholder name. */
export function imageWithAFinding(): Uint8Array {
  const b = blankImage();
  b[24] = (b[24] ?? 0) | 1;
  b.set([...text('<empty>'), 0xff], 98 + 8);
  return b;
}

/** A container whose embedded image has a non-zero byte in a reserved region: its check finds an error. */
export function containerWithAnError(): Uint8Array {
  const c = blankContainer();
  c[1911] = 1;
  fixChecksum(c);
  return c;
}
