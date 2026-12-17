// The shapes of what the functions take and return. Every one is generated: the document, the findings and the results
// from the schemas of spec/schema/ (scripts/gen-types.mjs), the error kinds, the contract's own shapes and the options
// from the API contract spec/dictionary/binding_api.json (scripts/contract-ts.mjs). Nothing is declared by hand here.
export type { RigpackDocument } from './generated/document.js';
export type { Finding } from './generated/findings.js';
export type { DetectOutput as Detected } from './generated/detect.js';
export type { CheckReportOutput as CheckReport } from './generated/check_report.js';
export type { InfoOutput as Info } from './generated/info.js';
export type { BuildResult } from './generated/build_result.js';
export type { ConvertResult } from './generated/convert.js';
export type { DiffOutput as DiffReport } from './generated/diff.js';
export type { DocumentValidation } from './generated/document_validation.js';
export type { DumpOutput, RegionDump } from './generated/dump.js';
export type {
  AppliedEffect,
  BuiltFile,
  ChannelList,
  ColumnReference,
  ChannelListsResult,
  ChannelsAddResult,
  ChannelsDeleteResult,
  ChannelsDuplicateResult,
  ChannelsGetResult,
  ChannelsMoveResult,
  ChannelsSetManyResult,
  ChannelsSetResult,
  ClassifiedPort,
  CommandDescription,
  DictEntry,
  DictLookupResult,
  DictSearchHit,
  DictSearchResult,
  DisplayFormat,
  EditedFile,
  FieldComparison,
  FieldCondition,
  FieldEffect,
  FieldInfo,
  GateVerdict,
  LinkSettings,
  ListLimits,
  LockedField,
  PackVersion,
  PortDescription,
  RadioDescriptor,
  ReferenceTag,
  RadioModel,
  RegionInfo,
  SetManyEntry,
  SettingInfo,
  SettingsGetResult,
  SettingsSetResult,
  SpecVersionResult,
} from './generated/contract.js';
