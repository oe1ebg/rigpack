//! The growing read plan (schema 0.3.6, capability P28, sans-IO part): the total size of a read comes from a size
//! field in the first block, within the limits the spec declares.
//!
//! The plan is pure data. It sends nothing and reads nothing itself: the machine that owns the read asks the first
//! block ([`ReadGrowth::first_block`]), hands its bytes to [`ReadGrowth::plan`] and reads the blocks that come back.
//! A size outside the limits is refused before any further block is planned.

use crate::error::{ProtoError, Result};
use crate::plan::{Block, ByteOrder, ReadGrowth};

/// The region name of every refusal of a growing plan.
pub const REGION: &str = "read_growth";

/// The blocks of a grown read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrownPlan {
    /// The total size the first block declared.
    pub total: usize,
    /// Every block, the first one included, in order. They cover `0..total` exactly once.
    pub blocks: Vec<Block>,
}

impl ReadGrowth {
    /// The first block: address 0, `block_size` bytes.
    pub fn first_block(&self) -> Block {
        Block {
            address: 0,
            length: self.block_size,
        }
    }

    /// The total size that the first block declares, within the limits.
    pub fn total(&self, first: &[u8]) -> Result<usize> {
        let bad = |message: String| ProtoError::Plan {
            step: REGION.to_string(),
            address: self.size_offset as u32,
            message,
        };
        let end = self.size_offset + self.size_width;
        let Some(raw) = first.get(self.size_offset..end) else {
            return Err(bad(format!(
                "the first block of {} bytes ends before the size field (offset {}, width {})",
                first.len(),
                self.size_offset,
                self.size_width
            )));
        };
        let value = match self.byte_order {
            ByteOrder::Be => raw.iter().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
            ByteOrder::Le => raw.iter().rev().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
        };
        match usize::try_from(value) {
            Ok(n) if (self.min_size..=self.max_size).contains(&n) => Ok(n),
            _ => Err(bad(format!(
                "the declared size {value} is outside the limits {} to {}",
                self.min_size, self.max_size
            ))),
        }
    }

    /// The grown plan from the bytes of the first block.
    pub fn plan(&self, first: &[u8]) -> Result<GrownPlan> {
        let total = self.total(first)?;
        let mut blocks = vec![self.first_block()];
        let mut a = self.block_size;
        while a < total {
            let length = self.block_size.min(total - a);
            blocks.push(Block {
                address: a as u32,
                length,
            });
            a += length;
        }
        Ok(GrownPlan { total, blocks })
    }
}
