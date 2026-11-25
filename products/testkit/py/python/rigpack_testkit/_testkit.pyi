"""Typed stubs of the native module (every name of ``rigpack_testkit.__all__``)."""

import os
from typing import Any, Dict, List, Optional, Union

Buffer = Union[bytes, bytearray, memoryview]
Document = Dict[str, Any]
PathLike = Union[str, "os.PathLike[str]"]

__version__: str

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

class DriverError(RigpackError):
    code: Optional[str]
    exit_code: int

class RefusedError(RigpackError): ...
class InternalError(RigpackError): ...

def detect(data: Buffer) -> Dict[str, Any]: ...
def check(data: Buffer, *, strict: bool = False) -> Dict[str, Any]: ...
def info(data: Buffer) -> Dict[str, Any]: ...
def export(data: Buffer, *, lossless: bool = False) -> Document: ...
def build(
    document: Document,
    template: Union[Buffer, Document, None] = None,
    to: Optional[str] = None,
    *,
    force: bool = False,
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
) -> Dict[str, Any]: ...
def diff(old: Buffer, new: Buffer) -> Dict[str, Any]: ...
def dump(data: Buffer, region: str, *, decoded: bool = False) -> Dict[str, Any]: ...
def regions(data: Buffer) -> List[Dict[str, Any]]: ...
def document_to_yaml(document: Document) -> str: ...
def document_from_yaml(text: str) -> Document: ...
def ports() -> List[Dict[str, Any]]: ...
def read(
    radio: str,
    model: str,
    *,
    port: Optional[str] = None,
    out: Optional[PathLike] = None,
    backup_dir: Optional[PathLike] = None,
    force: bool = False,
) -> Dict[str, Any]: ...
def identify(
    radio: Optional[str] = None, *, port: Optional[str] = None
) -> Dict[str, Any]: ...
def write(
    path: PathLike,
    *,
    radio: Optional[str] = None,
    port: Optional[str] = None,
    live: bool = False,
    backup_dir: Optional[PathLike] = None,
    all_blocks: bool = False,
) -> Dict[str, Any]: ...
