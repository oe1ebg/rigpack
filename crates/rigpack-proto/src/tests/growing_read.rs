//! The growing read plan (schema 0.3.6, capability P28, sans-IO part).

use crate::plan::{Block, ByteOrder, ReadGrowth};
use crate::ProtoError;

fn growth(order: ByteOrder, width: usize) -> ReadGrowth {
    ReadGrowth {
        size_offset: 2,
        size_width: width,
        byte_order: order,
        min_size: 8,
        max_size: 30,
        block_size: 8,
    }
}

/// A first block of 8 bytes that declares `total` in the size field.
fn first(g: &ReadGrowth, total: u64) -> Vec<u8> {
    let mut b = vec![0xEE; g.block_size];
    for i in 0..g.size_width {
        let byte = (total >> (8 * i)) as u8;
        let at = match g.byte_order {
            ByteOrder::Le => g.size_offset + i,
            ByteOrder::Be => g.size_offset + g.size_width - 1 - i,
        };
        b[at] = byte;
    }
    b
}

#[test]
fn the_planned_blocks_cover_every_total_exactly_once() {
    let g = growth(ByteOrder::Le, 2);
    assert_eq!(
        g.first_block(),
        Block {
            address: 0,
            length: 8
        }
    );
    for total in g.min_size..=g.max_size {
        let plan = g.plan(&first(&g, total as u64)).unwrap();
        assert_eq!(plan.total, total);
        let mut at = 0;
        for b in &plan.blocks {
            assert_eq!(b.address as usize, at);
            assert!(b.length >= 1 && b.length <= g.block_size);
            at += b.length;
        }
        assert_eq!(at, total, "total {total}");
        assert_eq!(plan.blocks[0], g.first_block());
    }
}

#[test]
fn a_total_equal_to_the_block_size_adds_no_block() {
    let g = growth(ByteOrder::Be, 1);
    let plan = g.plan(&first(&g, 8)).unwrap();
    assert_eq!(plan.blocks, vec![g.first_block()]);
}

#[test]
fn a_total_outside_the_limits_is_refused_with_the_region_and_the_field_offset() {
    let g = growth(ByteOrder::Le, 2);
    for total in [g.min_size as u64 - 1, g.max_size as u64 + 1, 0, 4096] {
        let e = g.plan(&first(&g, total)).unwrap_err();
        assert!(
            matches!(&e, ProtoError::Plan { step, address: 2, .. } if step == "read_growth"),
            "{total}: {e:?}"
        );
        assert!(e.to_string().contains("read_growth"));
    }
}

#[test]
fn both_byte_orders_and_every_width_are_read() {
    for order in [ByteOrder::Be, ByteOrder::Le] {
        for width in [1, 2, 4] {
            let g = growth(order, width);
            assert_eq!(g.total(&first(&g, 21)).unwrap(), 21, "{order:?} {width}");
        }
    }
    let g = growth(ByteOrder::Be, 4);
    let mut b = vec![0u8; 8];
    b[2..6].copy_from_slice(&[0, 0, 1, 0]);
    assert!(g.total(&b).is_err(), "256 is above the maximum");
    b[2..6].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    assert!(g.total(&b).is_err());
}

#[test]
fn a_first_block_shorter_than_the_size_field_is_refused_and_no_block_is_planned() {
    let g = growth(ByteOrder::Le, 4);
    for n in 0..6 {
        let e = g.plan(&vec![0u8; n]).unwrap_err();
        assert!(matches!(e, ProtoError::Plan { address: 2, .. }), "{n}");
    }
}
