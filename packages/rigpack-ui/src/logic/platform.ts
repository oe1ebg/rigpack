// What a host provides to the shell (ADR 0030 section 4): the API object (rigpack-js, handed in as a value) and a neutral
// Platform. The UI never touches a file system, a dialog, a port or a USB device itself, and never loads a module itself:
// rigpack-js is imported for types only.
import type * as Rigpack from 'rigpack-js';
import type { BackupOption, RadioInfo, Transport } from 'rigpack-js';

/**
 * The part of rigpack-js that the UI calls: the file functions, the edit functions, and the radio functions that read.
 * The one key that can change a radio is the optional `write` (ADR 0044): only the write panel of the advanced shell calls it.
 * There is no key for restore, live get or live set.
 */
export type RigpackApi = Pick<
  typeof Rigpack,
  | 'detect'
  | 'check'
  | 'info'
  | 'exportDocument'
  | 'build'
  | 'diff'
  | 'dump'
  | 'regions'
  | 'documentToYaml'
  | 'documentFromYaml'
  | 'channelLists'
  | 'channelsGet'
  | 'channelsSet'
  | 'channelsDelete'
  | 'settingsGet'
  | 'settingsSet'
  | 'radios'
  | 'identify'
  | 'read'
> & {
  /** The write function of rigpack-js. Without it the host offers no write: the advanced shell has no Write section. */
  write?: typeof Rigpack.write;
  /** The list edits of the channel editor. A host without one keeps working: the shell does not offer that operation. */
  channelsAdd?: typeof Rigpack.channelsAdd;
  channelsDuplicate?: typeof Rigpack.channelsDuplicate;
  channelsMove?: typeof Rigpack.channelsMove;
  channelsSetMany?: typeof Rigpack.channelsSetMany;
};

export interface OpenedFile {
  /** The file name without its directory. */
  name: string;
  bytes: Uint8Array;
}

export interface SaveRequest {
  /** Bytes of a file, or the text of a document. */
  data: Uint8Array | string;
  suggestedName: string;
}

/** How the user chose to reach a radio: the picker's entry. */
export type RadioWay = 'serial' | 'usb' | 'bluetooth';

export interface Platform {
  /** Ask the user for a file; nothing when they cancel. */
  openFile(): Promise<OpenedFile | null | undefined>;
  /** Offer data for saving under a suggested name. */
  saveFile(request: SaveRequest): Promise<void>;
  /**
   * Ask for a transport to the radio; nothing when the user cancels. `way` is the chosen entry of the picker. It is the
   * first awaited call of a read and of an identify, so a host can open the browser's device chooser within the user
   * gesture.
   */
  requestTransport(radio: RadioInfo, way?: RadioWay): Promise<Transport | null | undefined>;
  /** Where the full backup of a read goes; handed to `read` unchanged. */
  backup?: BackupOption;
  /**
   * Ask the user for a backup folder; the option it returns goes to `write` unchanged, nothing when the user cancels. Without
   * this member the panel uses `backup`. The core alone decides whether the folder is usable.
   */
  requestBackup?(): Promise<BackupOption | null | undefined>;
}
