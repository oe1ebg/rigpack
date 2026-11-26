// The read panel's logic (read only): the radios come from `radios()`, the models from the chosen descriptor, the transport from
// the Platform. The UI sends nothing to a radio itself; `read` and `identify` run the session core of rigpack-js. Nothing here
// changes a radio.
import type { BackupOption, IdentifyResult, Progress, RadioInfo, ReadOptions, ReadResult, Transport } from 'rigpack-js';
import { describeError } from './errors.js';
import type { Platform, RigpackApi } from './platform.js';

export type RadioModel = RadioInfo['models'][number];

/** The model choice of a descriptor, from its own `models`. */
export function modelsOf(radio: RadioInfo | undefined): RadioModel[] {
  return radio ? [...radio.models] : [];
}

/** The descriptor with this id, or `undefined`. */
export function findRadio(radios: readonly RadioInfo[], id: string): RadioInfo | undefined {
  return radios.find((r) => r.id === id);
}

/** One line about the link of a descriptor, from the descriptor alone. */
export function linkSummary(radio: RadioInfo): string {
  const link = radio.link;
  if (link.kind === 'stream') {
    const s = link.serial;
    return `serial, ${s.rate} baud, ${s.dataBits} data bits, parity ${s.parity}, ${s.stopBits} stop bits`;
  }
  return `USB packets, interface ${link.usb.interface}`;
}

/** The options of `read`: the radio, the model, the transport, the backup target when the Platform gave one, and the progress callback. */
export function readOptions(
  radio: string,
  model: string,
  transport: Transport,
  backup: BackupOption | undefined,
  onProgress: (p: Progress) => void,
): ReadOptions {
  const options: ReadOptions = { radio, model, transport, onProgress };
  if (backup !== undefined) options.backup = backup;
  return options;
}

export function progressText(p: Progress | null): string {
  if (!p) return '';
  return p.total > 0 ? `${p.step}: ${p.done} of ${p.total}` : p.step;
}

/** The name an image read from a radio is opened under. */
export function imageName(radio: string, model: string): string {
  return `${radio}-${model}.bin`;
}

export type ReadOutcome =
  | { status: 'cancelled' }
  | { status: 'failed'; error: string }
  | { status: 'done'; result: ReadResult; name: string };

/**
 * Read an image: ask the Platform for a transport (nothing when the user cancels: then `read` is not called), run `read` with
 * the Platform's backup target, and return the outcome. A failure is data, never a throw.
 */
export async function runRead(
  api: RigpackApi,
  platform: Platform,
  radio: RadioInfo,
  model: string,
  onProgress: (p: Progress) => void,
): Promise<ReadOutcome> {
  try {
    const transport = await platform.requestTransport(radio);
    if (!transport) return { status: 'cancelled' };
    const result = await api.read(readOptions(radio.id, model, transport, platform.backup, onProgress));
    return { status: 'done', result, name: imageName(radio.id, model) };
  } catch (e) {
    return { status: 'failed', error: describeError(e) };
  }
}

export type IdentifyOutcome = { status: 'cancelled' } | { status: 'failed'; error: string } | { status: 'done'; result: IdentifyResult };

export async function runIdentify(api: RigpackApi, platform: Platform, radio: RadioInfo): Promise<IdentifyOutcome> {
  try {
    const transport = await platform.requestTransport(radio);
    if (!transport) return { status: 'cancelled' };
    const result = await api.identify({ radio: radio.id, transport });
    return { status: 'done', result };
  } catch (e) {
    return { status: 'failed', error: describeError(e) };
  }
}
