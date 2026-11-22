//! Volatile byte ranges as absolute file spans (capability F23). The K2 read-back compare (SPEC R10) leaves them
//! out; this module only computes the spans.

use rigpack_spec::Region;

/// A volatile range of a region, placed in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolatileSpan {
    /// Key of the region that declares the range.
    pub region: String,
    /// Name of the range.
    pub name: String,
    /// Absolute file offset: the region offset plus the range offset.
    pub offset: usize,
    pub size: usize,
}

/// The volatile ranges of `regions` as absolute file spans, sorted by offset (then region key and name).
pub fn volatile_spans(regions: &[Region]) -> Vec<VolatileSpan> {
    let mut out: Vec<VolatileSpan> = regions
        .iter()
        .filter_map(|r| r.volatile.as_ref().map(|v| (r, v)))
        .flat_map(|(r, v)| {
            v.ranges.iter().map(|g| VolatileSpan {
                region: r.key.clone(),
                name: g.name.clone(),
                offset: r.offset.saturating_add(g.offset),
                size: g.size,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.offset, &a.region, &a.name).cmp(&(b.offset, &b.region, &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigpack_spec::{Volatile, VolatileRange};

    fn region(key: &str, offset: usize, ranges: &[(usize, usize, &str)]) -> Region {
        let mut r: Region = serde_json::from_value(serde_json::json!({
            "key": key, "format": "f", "layouts": ["l"], "offset": offset, "size": 64,
            "kind": "unused", "name": key
        }))
        .unwrap();
        if !ranges.is_empty() {
            r.volatile = Some(Volatile {
                ranges: ranges
                    .iter()
                    .map(|&(offset, size, name)| VolatileRange {
                        offset,
                        size,
                        name: name.into(),
                    })
                    .collect(),
                doc: None,
            });
        }
        r
    }

    #[test]
    fn spans_are_absolute_and_sorted_by_file_offset() {
        let regions = [
            region("late", 100, &[(8, 2, "x"), (1, 1, "y")]),
            region("none", 50, &[]),
            region("early", 10, &[(4, 3, "z")]),
        ];
        let spans = volatile_spans(&regions);
        let got: Vec<(&str, &str, usize, usize)> = spans
            .iter()
            .map(|s| (s.region.as_str(), s.name.as_str(), s.offset, s.size))
            .collect();
        assert_eq!(
            got,
            [
                ("early", "z", 14, 3),
                ("late", "y", 101, 1),
                ("late", "x", 108, 2)
            ]
        );
        assert!(volatile_spans(&[]).is_empty());
    }
}
