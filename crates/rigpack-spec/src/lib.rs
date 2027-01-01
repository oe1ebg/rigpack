//! `rigpack-spec`: the spec layer of rigpack (SPEC R2, R3, R7). Sans-IO: no sockets, no serial port, no async, no
//! `unsafe`.
//!
//! * [`schema`]: the kit schemas (`spec/schema/`), embedded, versioned, with validation.
//! * [`validate`]: the small JSON Schema validator for them.
//! * [`spec`]: the [`Spec`] of one pack, built from `&'static [(&'static str, &'static str)]` through
//!   [`embed_spec!`], validated against the schemas. There is no global spec and no constructor that takes data at
//!   run time (ADR 0003, ADR 0008).
//! * [`error`]: errors that carry offset and region name.

pub mod attributes;
pub mod container;
pub mod dependencies;
pub mod error;
pub mod masks;
pub mod schema;
pub mod spec;
pub mod tables;
pub mod validate;

pub use error::{Error, Location, Result};
pub use spec::{
    mask_of, Calculated, CalculatedSource, CheckCode, CheckRule, ChecksumDef, ConversionConstant,
    ConversionFilter, ConversionMap, ConversionParam, ConversionRefuse, ConversionRule,
    ConversionSource, ConversionText, CopyTransform, DisplayFormat, Enum, EnumValue, Field,
    FixedEntry, FormatDef, InUse, Layout, Links, ModelInfo, ModelStatus, NumberMap, NumberRange,
    Operand, Record, RecordOrder, Region, Ring, Scale, SelectCase, Spec, TextCopy, UndecodedRange,
    UnionCase, UnionDef, ValueSelect, VersionInfo, Volatile, VolatileRange,
};

pub use attributes::AttributeDef;
pub use dependencies::{Comparison, Condition, DependencyDef, EffectDef};
pub use masks::{MaskDef, MaskFunction};
pub use tables::{
    Below, Capacity, ClassDef, DerivedDef, DerivedKind, FallbackMember, FieldPath, IdKey, Identity,
    MemberList, MinMembers, ModelCapacity, OnDelete, OnMove, RefDef, RefTag, SortDef, TableDef,
};

#[cfg(test)]
mod attribute_tests;
#[cfg(test)]
mod dependency_tests;
#[cfg(test)]
mod mask_tests;
#[cfg(test)]
pub(crate) mod tests;
