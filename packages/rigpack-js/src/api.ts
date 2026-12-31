// The file functions: bytes in, plain data out. Each one hands its arguments to the WebAssembly module and returns what the
// core answers; the only logic here is turning the options object into the module's arguments and the thrown errors into
// `RigpackError`. The functions, their arguments and results are those of the API contract
// (spec/dictionary/binding_api.json): required arguments are positional, optional ones are properties of the trailing
// options object, whose property names are checked against the contract's (an unknown one is a `request` error).
import { RigpackError, guard } from './errors.js';
import { FUNCTION_OPTIONS } from './generated/contract.js';
import type {
  BuildOptions as ContractBuildOptions,
  BuiltFile,
  ConvertOptions as ContractConvertOptions,
  ChannelListsResult,
  ChannelsAddOptions,
  ChannelsAddResult,
  ChannelsDeleteOptions,
  ChannelsDeleteResult,
  ChannelsDuplicateOptions,
  ChannelsDuplicateResult,
  ChannelsGetOptions,
  ChannelsGetResult,
  ChannelsMoveOptions,
  ChannelsMoveResult,
  ChannelsSetManyOptions,
  ChannelsSetManyResult,
  ChannelsSetOptions,
  ChannelsSetResult,
  CheckOptions,
  ClassifiedPort,
  CommandDescription,
  DictLookupOptions,
  DictLookupResult,
  DictSearchOptions,
  DictSearchResult,
  DocumentSchemaOptions,
  DumpOptions,
  EditedFile,
  ExportDocumentOptions,
  LinkSettings,
  PortDescription,
  RegionInfo,
  SettingsGetOptions,
  SettingsGetResult,
  SettingsSetOptions,
  SettingsSetResult,
  SpecVersionResult,
  ValidateDocumentOptions,
} from './generated/contract.js';
import type {
  BuildResult,
  CheckReport,
  ConvertResult,
  Detected,
  DiffReport,
  DocumentValidation,
  Info,
  RegionDump,
  RigpackDocument,
} from './types.js';
import { wasm } from './wasm.js';

export type {
  ChannelsAddOptions,
  ChannelsDeleteOptions,
  ChannelsDuplicateOptions,
  ChannelsMoveOptions,
  ChannelsSetManyOptions,
  DictLookupOptions,
  DictSearchOptions,
  DocumentSchemaOptions,
  ChannelsGetOptions,
  ChannelsSetOptions,
  CheckOptions,
  DumpOptions,
  ExportDocumentOptions,
  SettingsGetOptions,
  SettingsSetOptions,
  ValidateDocumentOptions,
};
export type { ExportDocumentOptions as ExportOptions };

/** Options of `build`: the contract's `force`, and the base the document is built over (ADR 0024). */
export interface BuildOptions extends ContractBuildOptions {
  /** A file, or a document of the target format, that supplies what the document lacks. */
  template?: Uint8Array | RigpackDocument;
  /** The format key to build; default: the document's own. */
  to?: string;
}

/**
 * Options of `convert` beyond the contract's arguments (ADR 0024: `convert` takes the base it needs, exactly one of
 * `template` and `model`, and `force` as `build` does), and the contract's `options`: the pack options of the target
 * pack (ADR 0047), option name to string value.
 */
export interface ConvertOptions extends ContractConvertOptions {
  /** A file, or a document of the target format, that the target is built over. */
  template?: Uint8Array | RigpackDocument;
  /** A model of the target pack whose defaults the target is built over. */
  model?: string;
  /**
   * Parameters: of the model's defaults, and of the conversion rule (integers the rule declares, also over a
   * template). A missing, mistyped or out-of-range parameter of the rule is a `request` error.
   */
  params?: Record<string, unknown>;
  /** Build despite errors in the built file. */
  force?: boolean;
  /** The key of the conversion rule to run; default: the first rule between the two formats. */
  rule?: string;
}

// ADR 0024: the option names that the dictionary does not list as optional arguments but that the binding accepts beside
// them. The generated table (FUNCTION_OPTIONS) has the dictionary's own names.
const EXTRA_OPTIONS: Readonly<Record<string, readonly string[]>> = {
  build: ['template', 'to'],
  convert: ['template', 'model', 'params', 'force', 'rule'],
};

function bytesArg(value: unknown, what: string): Uint8Array {
  if (!(value instanceof Uint8Array)) {
    throw new RigpackError('request', `${what} must be a Uint8Array (a Buffer is one)`);
  }
  return value;
}

function textArg(value: unknown, what: string): string {
  if (typeof value !== 'string') throw new RigpackError('request', `${what} must be a string`);
  return value;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) && !(value instanceof Uint8Array);
}

function documentArg(value: unknown, what: string): RigpackDocument {
  if (!isRecord(value)) throw new RigpackError('request', `${what} must be a document (a plain object)`);
  return value as unknown as RigpackDocument;
}

function bytesOrDocument(value: unknown, what: string): Uint8Array | RigpackDocument {
  return value instanceof Uint8Array ? value : documentArg(value, what);
}

/** An integer argument (a slot). */
function intArg(value: unknown, what: string): number {
  if (typeof value !== 'number' || !Number.isSafeInteger(value)) {
    throw new RigpackError('request', `${what} must be an integer`);
  }
  return value;
}

function optionalBytes(value: unknown, what: string): Uint8Array | undefined {
  return value === undefined ? undefined : bytesArg(value, what);
}

function flag(value: unknown, what: string): boolean {
  if (value === undefined) return false;
  if (typeof value !== 'boolean') throw new RigpackError('request', `${what} must be a boolean`);
  return value;
}

function optionalText(value: unknown, what: string): string | undefined {
  return value === undefined ? undefined : textArg(value, what);
}

/** The pack options of export and build (ADR 0047): option name to string value. */
function packOptions(value: unknown): Record<string, string> | undefined {
  if (value === undefined) return undefined;
  if (!isRecord(value)) throw new RigpackError('request', 'options must be an object');
  for (const [name, v] of Object.entries(value)) {
    if (typeof v !== 'string') throw new RigpackError('request', `options: the value of ${JSON.stringify(name)} must be a string`);
  }
  return value as Record<string, string>;
}

/** The options object of `fn`: a plain object whose properties are among the optional arguments of the contract. */
function options<T extends object>(fn: string, given: T | undefined): T {
  if (given === undefined) return {} as T;
  if (!isRecord(given)) throw new RigpackError('request', `${fn}: the options must be an object`);
  const known = [...(FUNCTION_OPTIONS[fn] ?? []), ...(EXTRA_OPTIONS[fn] ?? [])];
  const unknown = Object.keys(given).filter((k) => !known.includes(k));
  if (unknown.length > 0) {
    throw new RigpackError(
      'request',
      `${fn}: unknown option ${unknown.map((k) => JSON.stringify(k)).join(', ')} (${known.join(', ') || 'none'})`,
    );
  }
  return given;
}

// ---- files ---------------------------------------------------------------------------------------------------------------

/** Identify a file by its content (never by its name). */
export function detect(bytes: Uint8Array): Detected {
  return guard(() => wasm.detect(bytesArg(bytes, 'bytes')) as Detected);
}

/** Check a file against the rules of its pack. With `strict` the report is `ok` only when it has no finding at all. */
export function check(bytes: Uint8Array, opts?: CheckOptions): CheckReport {
  return guard(() => {
    const o = options('check', opts);
    return wasm.check(bytesArg(bytes, 'bytes'), flag(o.strict, 'strict')) as CheckReport;
  });
}

/** The facts of a file (their keys depend on the format). */
export function info(bytes: Uint8Array): Info {
  return guard(() => wasm.info(bytesArg(bytes, 'bytes')) as Info);
}

/** The radio document of a file; with `lossless` it keeps every byte the document can express. */
export function exportDocument(bytes: Uint8Array, opts?: ExportDocumentOptions): RigpackDocument {
  return guard(() => {
    const o = options('exportDocument', opts);
    return wasm.exportDocument(
      bytesArg(bytes, 'bytes'),
      flag(o.lossless, 'lossless'),
      packOptions(o.options),
    ) as RigpackDocument;
  });
}

/**
 * Build the bytes of a file from a document. The built file is checked first and refused (kind `refused`) when the check
 * finds errors, unless `force`. The result holds the facts of the build and check, and the bytes under `data`.
 */
export function build(document: RigpackDocument, opts?: BuildOptions): BuiltFile<BuildResult> {
  return guard(() => {
    const o = options('build', opts);
    const template = o.template === undefined ? undefined : bytesOrDocument(o.template, 'template');
    return wasm.build(
      documentArg(document, 'document'),
      template,
      optionalText(o.to, 'to'),
      flag(o.force, 'force'),
      packOptions(o.options),
    ) as BuiltFile<BuildResult>;
  });
}

/**
 * Convert a document (or a file) to another pack and format. The target is built over a `template` or over the defaults of
 * a `model` (exactly one of the two), checked, and refused on errors unless `force`.
 */
export function convert(
  document: RigpackDocument | Uint8Array,
  toPack: string,
  to: string,
  opts?: ConvertOptions,
): BuiltFile<ConvertResult> {
  return guard(() => {
    const o = options('convert', opts);
    const template = o.template === undefined ? undefined : bytesOrDocument(o.template, 'template');
    const params = o.params === undefined ? undefined : documentArg(o.params, 'params');
    return wasm.convert(
      bytesOrDocument(document, 'document'),
      textArg(toPack, 'toPack'),
      textArg(to, 'to'),
      template,
      optionalText(o.model, 'model'),
      params,
      flag(o.force, 'force'),
      packOptions(o.options),
      optionalText(o.rule, 'rule'),
    ) as BuiltFile<ConvertResult>;
  });
}

/** Compare two files: the named values that differ and the byte ranges no named value explains. */
export function diff(oldBytes: Uint8Array, newBytes: Uint8Array): DiffReport {
  return guard(() => wasm.diff(bytesArg(oldBytes, 'old'), bytesArg(newBytes, 'new')) as DiffReport);
}

/** One region of a file: its bytes as hex (`RegionDump`), or with `decoded` its decoded values. */
export function dump(bytes: Uint8Array, region: string, opts?: { decoded?: false }): RegionDump;
export function dump(bytes: Uint8Array, region: string, opts: { decoded: true }): unknown;
export function dump(bytes: Uint8Array, region: string, opts?: DumpOptions): RegionDump | unknown {
  return guard(
    () =>
      wasm.dump(bytesArg(bytes, 'bytes'), textArg(region, 'region'), flag(options('dump', opts).decoded, 'decoded')) as
        | RegionDump
        | unknown,
  );
}

// ---- documents -------------------------------------------------------------------------------------------------------------

/** The regions of a file in the spec's tiling: kind, place, parent (from the spec) and offset space of each. */
export function regions(bytes: Uint8Array): RegionInfo[] {
  return guard(() => wasm.regions(bytesArg(bytes, 'bytes')) as RegionInfo[]);
}

/** The YAML text of a document (stable layout). */
export function documentToYaml(document: RigpackDocument): string {
  return guard(() => wasm.documentToYaml(documentArg(document, 'document')) as string);
}

/** A document from its YAML text (JSON is YAML). */
export function documentFromYaml(text: string): RigpackDocument {
  return guard(() => wasm.documentFromYaml(textArg(text, 'text')) as RigpackDocument);
}

/**
 * The generated JSON Schema (draft 2020-12) of the documents that a format exports, in plain or, with `lossless`, lossless
 * mode (ADR 0033 WP6). It is built from the pack's dictionaries and names the pack, format, mode and layouts under
 * `x-rigpack`. Without `layout` it merges every layout of the format; `pack` is needed only when two packs have a format
 * of that key.
 */
export function documentSchema(format: string, opts?: DocumentSchemaOptions): Record<string, unknown> {
  return guard(() => {
    const o = options('documentSchema', opts);
    return wasm.documentSchema(
      textArg(format, 'format'),
      flag(o.lossless, 'lossless'),
      optionalText(o.pack, 'pack'),
      optionalText(o.layout, 'layout'),
    ) as Record<string, unknown>;
  });
}

/**
 * Check a document against the generated schema of its pack and format. The format is `format` or the document's
 * `source.format`, the pack `pack` or the document's `pack`, the mode `lossless` (default plain). Each violation names a
 * JSON Pointer path and the schema keyword; no message repeats a value of the document.
 */
export function validateDocument(document: RigpackDocument, opts?: ValidateDocumentOptions): DocumentValidation {
  return guard(() => {
    const o = options('validateDocument', opts);
    return wasm.validateDocument(
      documentArg(document, 'document'),
      flag(o.lossless, 'lossless'),
      optionalText(o.pack, 'pack'),
      optionalText(o.format, 'format'),
    ) as DocumentValidation;
  });
}

// ---- edits (ADR 0030) ----------------------------------------------------------------------------------------------------
// The lists and settings of a document and their edits. A document is a lossless one (`exportDocument(bytes, { lossless:
// true })`); when it has redacted secret values, `template` is the original file that holds them (SPEC R20). The rules live
// in the Rust core: a result with `applied: false` says in `findings` what the dictionary's rules refused, and has no
// document and no `data`. A bad request (an unknown or read-only key, a value of the wrong kind, outside the choices or the
// range) throws kind `request`.

/** The lists a pack's documents have: the tables of its dictionary. */
export function channelLists(pack: string): ChannelListsResult {
  return guard(() => wasm.channelLists(textArg(pack, 'pack')) as ChannelListsResult);
}

/** The live entries of a list, and its columns (type, choices, range, unit, read-only). */
export function channelsGet(document: RigpackDocument, list: string, opts?: ChannelsGetOptions): ChannelsGetResult {
  return guard(() => {
    const o = options('channelsGet', opts);
    return wasm.channelsGet(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
    ) as ChannelsGetResult;
  });
}

/**
 * Set fields of the entry named by `slot`, or create it when no live entry has that name. The result holds the edited
 * document and the edited file under `data`; the input is not changed.
 */
export function channelsSet(
  document: RigpackDocument,
  list: string,
  slot: number,
  values: Record<string, unknown>,
  opts?: ChannelsSetOptions,
): EditedFile<ChannelsSetResult> {
  return guard(() => {
    const o = options('channelsSet', opts);
    if (!isRecord(values)) throw new RigpackError('request', 'values must be an object');
    return wasm.channelsSet(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      intArg(slot, 'slot'),
      values,
    ) as EditedFile<ChannelsSetResult>;
  });
}

/** Remove the entries named by `slots` in one step; the result holds the edited document and file, or the refusal. */
export function channelsDelete(
  document: RigpackDocument,
  list: string,
  slots: number[],
  opts?: ChannelsDeleteOptions,
): EditedFile<ChannelsDeleteResult> {
  return guard(() => {
    const o = options('channelsDelete', opts);
    if (!Array.isArray(slots)) throw new RigpackError('request', 'slots must be a list of integers');
    return wasm.channelsDelete(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      slots.map((s) => intArg(s, 'slots')),
    ) as EditedFile<ChannelsDeleteResult>;
  });
}

/**
 * Add one entry from `values` and the dictionary defaults, at the next free place or at `opts.at` (a slot, a position or an
 * id, as the list is addressed). The result holds the new entry's `slot`, the edited document and the edited file under
 * `data`, or the refusal; the input is not changed.
 */
export function channelsAdd(
  document: RigpackDocument,
  list: string,
  values: Record<string, unknown>,
  opts?: ChannelsAddOptions,
): EditedFile<ChannelsAddResult> {
  return guard(() => {
    const o = options('channelsAdd', opts);
    if (!isRecord(values)) throw new RigpackError('request', 'values must be an object');
    return wasm.channelsAdd(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      values,
      optionalInt(o.at, 'at'),
    ) as EditedFile<ChannelsAddResult>;
  });
}

/** Add a copy of the live entry named `slot`, at the next free place or at `opts.at`. */
export function channelsDuplicate(
  document: RigpackDocument,
  list: string,
  slot: number,
  opts?: ChannelsDuplicateOptions,
): EditedFile<ChannelsDuplicateResult> {
  return guard(() => {
    const o = options('channelsDuplicate', opts);
    return wasm.channelsDuplicate(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      intArg(slot, 'slot'),
      optionalInt(o.at, 'at'),
    ) as EditedFile<ChannelsDuplicateResult>;
  });
}

/** Move the live entry named `slot` to the place `to`; references follow or stay as the dictionary declares. */
export function channelsMove(
  document: RigpackDocument,
  list: string,
  slot: number,
  to: number,
  opts?: ChannelsMoveOptions,
): EditedFile<ChannelsMoveResult> {
  return guard(() => {
    const o = options('channelsMove', opts);
    return wasm.channelsMove(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      intArg(slot, 'slot'),
      intArg(to, 'to'),
    ) as EditedFile<ChannelsMoveResult>;
  });
}

/** Change several live entries in one atomic step: every item (`{slot, values}`) is applied, or none. */
export function channelsSetMany(
  document: RigpackDocument,
  list: string,
  items: { slot: number; values: Record<string, unknown> }[],
  opts?: ChannelsSetManyOptions,
): EditedFile<ChannelsSetManyResult> {
  return guard(() => {
    const o = options('channelsSetMany', opts);
    if (!Array.isArray(items)) throw new RigpackError('request', 'items must be a list of slot and values');
    const checked = items.map((item) => {
      if (!isRecord(item) || !isRecord(item.values)) {
        throw new RigpackError('request', 'items must be a list of slot and values');
      }
      return { slot: intArg(item.slot, 'slot'), values: item.values };
    });
    return wasm.channelsSetMany(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(list, 'list'),
      checked,
    ) as EditedFile<ChannelsSetManyResult>;
  });
}

/** The settings of a document with their field data and values, or with `setting` the one that is named. */
export function settingsGet(document: RigpackDocument, opts?: SettingsGetOptions): SettingsGetResult {
  return guard(() => {
    const o = options('settingsGet', opts);
    return wasm.settingsGet(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      optionalText(o.setting, 'setting'),
    ) as SettingsGetResult;
  });
}

/** Set one setting; the result holds the old and the new value, the edited document and the edited file under `data`. */
export function settingsSet(
  document: RigpackDocument,
  setting: string,
  value: unknown,
  opts?: SettingsSetOptions,
): EditedFile<SettingsSetResult> {
  return guard(() => {
    const o = options('settingsSet', opts);
    return wasm.settingsSet(
      documentArg(document, 'document'),
      optionalBytes(o.template, 'template'),
      textArg(setting, 'setting'),
      value,
    ) as EditedFile<SettingsSetResult>;
  });
}

// ---- the dictionaries (ADR 0031) --------------------------------------------------------------------------------------------
// Lookup, search, versions and the meaning of a command over the dictionaries the product compiled in. The rules live in the
// Rust core. `limit` is clamped to 1 to 200 (default 50); `pack` restricts to one pack, and an unknown pack is a `request`
// error. `commandDescribe` never sends anything: its gate verdicts come from the read-only explain function, with the empty
// session.

function optionalInt(value: unknown, what: string): number | undefined {
  return value === undefined ? undefined : intArg(value, what);
}

/** The dictionary entries of the packs whose key, or whose identifier field, is `key` (case-insensitive). */
export function dictLookup(key: string, opts?: DictLookupOptions): DictLookupResult {
  return guard(() => {
    const o = options('dictLookup', opts);
    return wasm.dictLookup(
      textArg(key, 'key'),
      optionalInt(o.limit, 'limit'),
      optionalText(o.pack, 'pack'),
    ) as DictLookupResult;
  });
}

/** The dictionary entries that contain every word of `query` in their key, name or doc. */
export function dictSearch(query: string, opts?: DictSearchOptions): DictSearchResult {
  return guard(() => {
    const o = options('dictSearch', opts);
    return wasm.dictSearch(
      textArg(query, 'query'),
      optionalInt(o.limit, 'limit'),
      optionalText(o.pack, 'pack'),
    ) as DictSearchResult;
  });
}

/** The versions of the kit, of its schemas and of the packs. */
export function specVersion(): SpecVersionResult {
  return guard(() => wasm.specVersion() as SpecVersionResult);
}

/** What a command key or a whole frame (lower-case hex) means in a pack, with what the read and the write gate say. */
export function commandDescribe(pack: string, frame: string): CommandDescription {
  return guard(() => wasm.commandDescribe(textArg(pack, 'pack'), textArg(frame, 'frame')) as CommandDescription);
}

// ---- the serial link (ADR 0031, step 2) -------------------------------------------------------------------------------------
// The class of each described serial port under the port rules of the packs compiled in, and the serial settings of a pack.
// Pure: nothing is opened. A result carries no USB id.

/** The class of each serial port (`programming`, `candidate`, `excluded` or `unclassified`), in the order of `ports`. */
export function classifyPorts(ports: PortDescription[]): ClassifiedPort[] {
  return guard(() => {
    if (!Array.isArray(ports)) throw new RigpackError('request', 'ports must be a list');
    return wasm.classifyPorts(ports) as ClassifiedPort[];
  });
}

/** The serial settings of a pack's link. An unknown pack is `request`; a pack without a serial transport is `unsupported`. */
export function linkSettings(pack: string): LinkSettings {
  return guard(() => wasm.linkSettings(textArg(pack, 'pack')) as LinkSettings);
}
