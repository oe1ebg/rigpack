"""The test product of rigpack's Python binding (SPEC R12, ADR 0024): the synthetic packs toyclone and toypacket.

The functions take ``bytes`` (also ``bytearray`` and ``memoryview``) and plain-data documents (``dict``) and return plain
data. Every call runs the codec of the compiled kit; nothing is loaded at run time. ``ports``, ``read``, ``write`` and
``identify`` run as the product's command line commands and return their JSON results: Python gets no machine and sends no frame.
A failure is an exception of the class ``RigpackError`` or one of its subclasses, one per ``error_kinds`` entry of
``spec/dictionary/binding_api.json``.
"""

from rigpack_testkit._testkit import (
    DocumentError,
    DriverError,
    FieldTypeError,
    InternalError,
    JsonError,
    ParseError,
    RefusedError,
    RequestError,
    RigpackError,
    SpecError,
    TransportError,
    UnknownFormatError,
    UnsupportedError,
    __version__,
    build,
    check,
    convert,
    detect,
    diff,
    document_from_yaml,
    document_to_yaml,
    dump,
    export,
    identify,
    info,
    ports,
    read,
    regions,
    write,
)

__all__ = [
    "DocumentError",
    "DriverError",
    "FieldTypeError",
    "InternalError",
    "JsonError",
    "ParseError",
    "RefusedError",
    "RequestError",
    "RigpackError",
    "SpecError",
    "TransportError",
    "UnknownFormatError",
    "UnsupportedError",
    "__version__",
    "build",
    "check",
    "convert",
    "detect",
    "diff",
    "document_from_yaml",
    "document_to_yaml",
    "dump",
    "export",
    "identify",
    "info",
    "ports",
    "read",
    "regions",
    "write",
]
