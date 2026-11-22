//! A [`View`] is the byte buffer a rule looks at plus the map from its offsets to offsets in the checked file.
//!
//! The offsets of `fields.json` regions are offsets in the *view*: the file itself (identity), the de-obfuscated body
//! of a file with a header (file offset = header size + body offset) or an image reassembled from the frames of a
//! stream (file offset = the place of the frame that carried the byte). Findings always report file offsets
//! (`check.json` conventions.offset).

/// One run of a reassembled image that came from one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    /// Offset in the view (the image address of the first byte).
    pub local: usize,
    pub len: usize,
    /// Offset in the file of the first byte.
    pub file: usize,
}

/// How a view offset becomes a file offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffMap {
    /// `file = local + shift`.
    Shift(usize),
    /// Runs from the frames of a stream; a byte outside every run was not carried by the file.
    Segs(Vec<Seg>),
}

/// The bytes a rule examines and where they came from.
#[derive(Debug, Clone)]
pub struct View<'a> {
    pub data: &'a [u8],
    pub map: OffMap,
}

impl<'a> View<'a> {
    /// The checked file itself.
    pub fn file(data: &'a [u8]) -> Self {
        View {
            data,
            map: OffMap::Shift(0),
        }
    }

    /// A buffer that starts at `shift` in the file.
    pub fn shifted(data: &'a [u8], shift: usize) -> Self {
        View {
            data,
            map: OffMap::Shift(shift),
        }
    }

    /// File offset of the byte at `local`, `None` when the file does not carry that byte.
    pub fn file_offset(&self, local: usize) -> Option<usize> {
        match &self.map {
            OffMap::Shift(s) => Some(local + s),
            OffMap::Segs(segs) => segs
                .iter()
                .find(|s| s.local <= local && local < s.local + s.len)
                .map(|s| s.file + (local - s.local)),
        }
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn get(&self, from: usize, len: usize) -> Option<&'a [u8]> {
        self.data.get(from..from.checked_add(len)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_and_segments_map_offsets() {
        let d = [0u8; 8];
        let v = View::file(&d);
        assert_eq!(v.file_offset(3), Some(3));
        assert_eq!((v.len(), v.is_empty()), (8, false));
        assert_eq!(v.get(2, 3).map(<[u8]>::len), Some(3));
        assert!(v.get(7, 3).is_none());
        assert!(v.get(usize::MAX, 2).is_none());
        let s = View::shifted(&d, 40);
        assert_eq!(s.file_offset(4), Some(44));
        let segs = View {
            data: &d,
            map: OffMap::Segs(vec![
                Seg {
                    local: 0,
                    len: 4,
                    file: 10,
                },
                Seg {
                    local: 6,
                    len: 2,
                    file: 30,
                },
            ]),
        };
        assert_eq!(segs.file_offset(3), Some(13));
        assert_eq!(segs.file_offset(4), None);
        assert_eq!(segs.file_offset(7), Some(31));
        assert!(View::file(&[]).is_empty());
    }
}
