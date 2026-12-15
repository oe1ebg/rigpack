// `rigpack-js` (SPEC R12, ADR 0025, ADR 0036): the file functions of a product's kit, compiled to WebAssembly behind plain functions.
// The package carries no module: the product builds its own crate and hands the glue to `initRigpack` once.
// Documents are plain objects typed by the generated types of `spec/schema/`; files are `Uint8Array`; errors are
// `RigpackError`. The radio functions (`identify`, `read`, `write`) run the Rust session core over a transport through an async
// pump (ADR 0028): a transport sends only the bytes of a send step of the core, as a `SendFrame` only the pump makes. A
// write takes the image as the core's input file and a live write needs `live === true`. The edit functions (channel lists,
// channels with add, duplicate, move and set-many, settings; ADR 0030, ADR 0043) change documents only. There is no live get or set and no capture.
export {
  build,
  channelLists,
  channelsAdd,
  channelsDelete,
  channelsDuplicate,
  channelsGet,
  channelsMove,
  channelsSet,
  channelsSetMany,
  check,
  classifyPorts,
  commandDescribe,
  convert,
  detect,
  dictLookup,
  dictSearch,
  diff,
  documentFromYaml,
  documentSchema,
  documentToYaml,
  dump,
  exportDocument,
  info,
  linkSettings,
  regions,
  settingsGet,
  settingsSet,
  specVersion,
  validateDocument,
} from './api.js';
export type {
  BuildOptions,
  ChannelsAddOptions,
  ChannelsDeleteOptions,
  ChannelsDuplicateOptions,
  ChannelsGetOptions,
  ChannelsMoveOptions,
  ChannelsSetManyOptions,
  ChannelsSetOptions,
  CheckOptions,
  ConvertOptions,
  DictLookupOptions,
  DictSearchOptions,
  DocumentSchemaOptions,
  DumpOptions,
  ExportDocumentOptions,
  ExportOptions,
  SettingsGetOptions,
  SettingsSetOptions,
  ValidateDocumentOptions,
} from './api.js';
export { initRigpack } from './wasm.js';
export type { InitArgument, RigpackGlue } from './wasm.js';
export { ERROR_KINDS, RigpackError } from './errors.js';
export type { RigpackErrorDetails, RigpackErrorKind } from './errors.js';
export type * from './types.js';
export { identify, radios, read, requestBluetoothDevice, requestUsbDevice, write } from './radio/api.js';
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
  BleLink,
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
export { webBluetooth } from './radio/webbluetooth.js';
export type {
  WebBluetoothCharacteristicLike,
  WebBluetoothDeviceLike,
  WebBluetoothOptions,
} from './radio/webbluetooth.js';
