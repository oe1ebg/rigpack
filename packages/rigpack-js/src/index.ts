// `rigpack-js` (SPEC R12, ADR 0025): the file functions of a product's kit, compiled to WebAssembly behind plain functions.
// Documents are plain objects typed by the generated types of `spec/schema/`; files are `Uint8Array`; errors are
// `RigpackError`. The radio functions (`identify`, `read`, `write`) run the Rust session core over a transport through an async
// pump (ADR 0028): a transport sends only the bytes of a send step of the core, as a `SendFrame` only the pump makes. A
// write takes the image as the core's input file and a live write needs `live === true`. There is no live get or set and
// no capture.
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
export { identify, radios, read, requestUsbDevice, write } from './radio/api.js';
export type {
  BackupEnvironment,
  BackupOption,
  IdentifyOptions,
  IdentifyResult,
  ReadOptions,
  ReadResult,
  WriteOptions,
  WriteResult,
} from './radio/api.js';
export type { DirectoryHandleLike } from './radio/backup.js';
export type { Progress } from './radio/pump.js';
export type { SendFrame, VendorCall } from './radio/frame.js';
export { TransportFailure } from './radio/transport.js';
export type {
  Control,
  FailureReason,
  MappedRequest,
  RadioInfo,
  RadioLink,
  SerialLink,
  Transport,
  UsbLink,
} from './radio/transport.js';
export { nodeSerial } from './radio/node-serial.js';
export type { NodeSerialOptions, NodeSerialPortConstructor, NodeSerialPortLike } from './radio/node-serial.js';
export { requestPort, webSerial } from './radio/webserial.js';
export type { WebSerialPortLike } from './radio/webserial.js';
export { webUsb } from './radio/webusb.js';
export type { WebUsbDeviceLike } from './radio/webusb.js';
