"""Typed stubs of the native module (every name of ``rigpack_testkit.__all__``)."""

import os
from typing import Any, Dict, List, Mapping, Optional, TypedDict, Union

Buffer = Union[bytes, bytearray, memoryview]
Document = Dict[str, Any]
PathLike = Union[str, "os.PathLike[str]"]

__version__: str

# The shapes of the edit results (the dependency state of schema 0.1.12). They are aliases of the stub, not names of the
# package: a result is a plain dict.
FieldComparison = TypedDict(
    "FieldComparison", {"op": str, "value": Any, "values": Optional[List[Any]]}
)
FieldCondition = TypedDict(
    "FieldCondition",
    {"field": str, "op": str, "value": Any, "values": Optional[List[Any]]},
)
FieldEffect = TypedDict(
    "FieldEffect",
    {"target": str, "action": str, "value": Any, "when": Optional[FieldComparison]},
)
# `editable` is false for a read-only field and, for a setting, while its condition does not hold; `blocked_by` is the
# document key of the condition field then; `condition` and `effects` are the declared rule (None and [] without one).
# The `limits` of a list, of the `channels_get` result and of a member column or setting: the most (`capacity`) and the
# fewest (`minimum`) entries or members. A limit that is not known is absent, and so is `limits` without any; the key
# `limits` is optional on those four shapes.
ListLimits = TypedDict("ListLimits", {"capacity": int, "minimum": int}, total=False)
# The `references` of a column of channels_get and of a setting of settings_get: one entry per reference of the field.
# The key `references` is optional on both shapes: a field without a reference has none. `keep`, `target_key`, `tag`,
# `name_key`, `substitute_key` and `eligible` are present only when they apply; `list`, `base` and `none` are always present.
ReferenceTag = TypedDict("ReferenceTag", {"key": str, "value": Any})
ColumnReference = TypedDict(
    "ColumnReference",
    {
        "list": str,
        "base": int,
        "none": List[int],
        "keep": List[int],
        "target_key": str,
        "tag": ReferenceTag,
        "name_key": str,
        "substitute_key": str,
        "eligible": List[FieldCondition],
    },
    total=False,
)
FieldInfo = TypedDict(
    "FieldInfo",
    {
        "key": str,
        "type": str,
        "choices": Optional[List[str]],
        "range": Optional[Dict[str, Any]],
        "unit": Optional[str],
        "read_only": bool,
        "editable": bool,
        "blocked_by": Optional[str],
        "condition": Optional[FieldCondition],
        "effects": List[FieldEffect],
    },
)
# `result["effects"]` of channels_set and settings_set: the side effects that the edit applied.
AppliedEffect = TypedDict(
    "AppliedEffect",
    {"target": str, "action": str, "old": Any, "new": Any, "cause": str},
)
# `result["locked"]` of channels_get: the fields of the live entries that their condition locks.
LockedField = TypedDict(
    "LockedField", {"slot": int, "key": str, "blocked_by": str}
)

class RigpackError(Exception):
    kind: str

class ParseError(RigpackError):
    offset: int
    region: str

class UnknownFormatError(RigpackError): ...
class SpecError(RigpackError): ...
class DocumentError(RigpackError): ...
class FieldTypeError(RigpackError): ...
class UnsupportedError(RigpackError): ...
class RequestError(RigpackError): ...
class JsonError(RigpackError): ...
class TransportError(RigpackError):
    code: Optional[str]
    exit_code: int
    # Set on the error of an `identify`, `read`, `write` or `restore` run only: the unsolicited radio events collected
    # before the failure, each a dict with "session", "id", "at_ms" and "hex"; empty when none arrived.
    events: List[Dict[str, Any]]
    # Set on the error of a `restore` run only, and only when a step of the run failed: "write", "restart" or
    # "live-set". An error raised by a check before the first step has no such attribute.
    step: str

class DriverError(RigpackError):
    code: Optional[str]
    exit_code: int
    # Set on the error of an `identify`, `read`, `write` or `restore` run only: the unsolicited radio events collected
    # before the failure, each a dict with "session", "id", "at_ms" and "hex"; empty when none arrived.
    events: List[Dict[str, Any]]
    # Set on the error of a `restore` run only, and only when a step of the run failed: "write", "restart" or
    # "live-set". An error raised by a check before the first step has no such attribute.
    step: str

class RefusedError(RigpackError): ...
class InternalError(RigpackError): ...

def detect(data: Buffer) -> Dict[str, Any]: ...
def check(data: Buffer, *, strict: bool = False) -> Dict[str, Any]: ...
def info(data: Buffer) -> Dict[str, Any]: ...
def export(
    data: Buffer, *, lossless: bool = False, options: Optional[Mapping[str, str]] = None
) -> Document: ...
def build(
    document: Document,
    template: Union[Buffer, Document, None] = None,
    to: Optional[str] = None,
    *,
    force: bool = False,
    options: Optional[Mapping[str, str]] = None,
) -> Dict[str, Any]: ...
def convert(
    document: Union[Document, Buffer],
    to_pack: str,
    to: str,
    *,
    template: Union[Buffer, Document, None] = None,
    model: Optional[str] = None,
    params: Optional[Dict[str, Any]] = None,
    force: bool = False,
    options: Optional[Dict[str, str]] = None,
    rule: Optional[str] = None,
) -> Dict[str, Any]: ...
def diff(old: Buffer, new: Buffer) -> Dict[str, Any]: ...
def dump(data: Buffer, region: str, *, decoded: bool = False) -> Dict[str, Any]: ...
def regions(data: Buffer) -> List[Dict[str, Any]]: ...
def dict_lookup(key: str, *, limit: Optional[int] = None, pack: Optional[str] = None) -> Dict[str, Any]: ...
def dict_search(query: str, *, limit: Optional[int] = None, pack: Optional[str] = None) -> Dict[str, Any]: ...
def spec_version() -> Dict[str, Any]: ...
def command_describe(pack: str, frame: str) -> Dict[str, Any]: ...
def classify_ports(ports: List[Dict[str, Any]]) -> List[Dict[str, Any]]: ...
def link_settings(pack: str) -> Dict[str, Any]: ...
def channel_lists(pack: str) -> Dict[str, Any]: ...
def channels_get(
    document: Document, list: str, *, template: Optional[Buffer] = None
) -> Dict[str, Any]: ...
def channels_set(
    document: Document,
    list: str,
    slot: int,
    values: Dict[str, Any],
    *,
    template: Optional[Buffer] = None,
) -> Dict[str, Any]: ...
def channels_delete(
    document: Document, list: str, slots: List[int], *, template: Optional[Buffer] = None
) -> Dict[str, Any]: ...
def channels_add(
    document: Document,
    list: str,
    values: Dict[str, Any],
    *,
    at: Optional[int] = None,
    template: Optional[Buffer] = None,
) -> Dict[str, Any]: ...
def channels_duplicate(
    document: Document,
    list: str,
    slot: int,
    *,
    at: Optional[int] = None,
    template: Optional[Buffer] = None,
) -> Dict[str, Any]: ...
def channels_move(
    document: Document, list: str, slot: int, to: int, *, template: Optional[Buffer] = None
) -> Dict[str, Any]: ...
def channels_set_many(
    document: Document,
    list: str,
    items: List[Dict[str, Any]],
    *,
    template: Optional[Buffer] = None,
) -> Dict[str, Any]: ...
def settings_get(
    document: Document, setting: Optional[str] = None, *, template: Optional[Buffer] = None
) -> Dict[str, Any]: ...
def settings_set(
    document: Document, setting: str, value: Any, *, template: Optional[Buffer] = None
) -> Dict[str, Any]: ...
def document_schema(
    format: str,
    *,
    lossless: bool = False,
    pack: Optional[str] = None,
    layout: Optional[str] = None,
) -> Dict[str, Any]: ...
def validate_document(
    document: Document,
    *,
    lossless: bool = False,
    pack: Optional[str] = None,
    format: Optional[str] = None,
) -> Dict[str, Any]: ...
def document_to_yaml(document: Document) -> str: ...
def document_from_yaml(text: str) -> Document: ...
def capture_export(data: Buffer) -> bytes: ...
def capture_import(data: Buffer) -> Dict[str, Any]: ...
def ports(*, include_all: bool = False) -> List[Dict[str, Any]]: ...
def read(
    radio: str,
    model: str,
    *,
    port: Optional[str] = None,
    out: Optional[PathLike] = None,
    backup_dir: Optional[PathLike] = None,
    force: bool = False,
    # `mode` is "plan" (the default), "radio-started", "grown", "prepared" or "prepared-announced"; another text is a RequestError.
    mode: Optional[str] = None,
    # the secret of this run only, or the name of the variable that holds it (not both; a str, else RequestError). It is
    # never put into the command line and never into a result, an error or an event.
    secret: Optional[str] = None,
    secret_env: Optional[str] = None,
) -> Dict[str, Any]: ...
# `identify`, `read`, `write` and `restore` can be interrupted with Ctrl-C: at each progress point the call checks for a
# pending KeyboardInterrupt, and then raises a driver-kind error with code "interrupted" (or "live-interrupted" in the
# live-set step of a restore; exit_code 1) whose __cause__ is the KeyboardInterrupt. The radio's leave frame (and the
# read-back of a write that was sent) is all that runs after it. No parameter takes part in this.
def read_diagnostic(
    radio: str,
    model: str,
    region: int,
    *,
    port: Optional[str] = None,
    backup_dir: Optional[PathLike] = None,
) -> Dict[str, Any]: ...
def read_record(
    radio: str,
    model: str,
    id: int,
    sub: int,
    *,
    port: Optional[str] = None,
) -> Dict[str, Any]: ...
def files_list(
    radio: str,
    model: str,
    *,
    port: Optional[str] = None,
) -> Dict[str, Any]: ...
def files_export(
    radio: str,
    model: str,
    entry: int,
    out_dir: PathLike,
    *,
    port: Optional[str] = None,
) -> Dict[str, Any]: ...
def device_info(
    radio: str,
    model: str,
    *,
    port: Optional[str] = None,
    include_private: bool = False,
) -> Dict[str, Any]: ...
# The results of `identify`, `read`, `write` and `restore` hold "events": the unsolicited radio events of the run, in
# arrival order (dicts with "session", "id", "at_ms" and "hex"); an empty list when none arrived.
def identify(
    radio: Optional[str] = None, *, port: Optional[str] = None
) -> Dict[str, Any]: ...
def restore(
    file: PathLike,
    port: Optional[str] = None,
    radio: Optional[str] = None,
    items: Optional[Dict[str, Any]] = None,
    live: bool = False,
    backup_dir: Optional[PathLike] = None,
    allow_unverified: bool = False,
    operator_values: Optional[Mapping[str, Union[int, str]]] = None,
) -> Dict[str, Any]: ...
def write(
    path: PathLike,
    *,
    radio: Optional[str] = None,
    port: Optional[str] = None,
    live: bool = False,
    backup_dir: Optional[PathLike] = None,
    all_blocks: bool = False,
    confirm_variant: bool = False,
    host_name: Optional[str] = None,
    adapter_address: Optional[str] = None,
    allow_unverified: bool = False,
    clone: bool = False,
    allow_secret_change: bool = False,
    operator_values: Optional[Mapping[str, Union[int, str]]] = None,
    secret: Optional[str] = None,
    secret_env: Optional[str] = None,
    expected_plan: Optional[str] = None,
) -> Dict[str, Any]: ...
