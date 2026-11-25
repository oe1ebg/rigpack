// `rigpack-js` (SPEC R12, ADR 0025): the file functions of a product's kit, compiled to WebAssembly behind plain functions.
// Documents are plain objects typed by the generated types of `spec/schema/`; files are `Uint8Array`; errors are
// `RigpackError`. There is no machine and no transport: nothing here sends or receives frame bytes.
export {
  build,
  check,
  convert,
  detect,
  diff,
  documentFromYaml,
  documentToYaml,
  dump,
  exportDocument,
  info,
  regions,
} from './api.js';
export type {
  BuildOptions,
  CheckOptions,
  ConvertOptions,
  DumpOptions,
  ExportDocumentOptions,
  ExportOptions,
} from './api.js';
export { ERROR_KINDS, RigpackError } from './errors.js';
export type { RigpackErrorDetails, RigpackErrorKind } from './errors.js';
export type * from './types.js';
