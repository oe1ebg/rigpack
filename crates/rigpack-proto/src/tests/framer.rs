use crate::framer::{FixedFramer, Framer, LengthFramer, TerminatorFramer};
use crate::plan::ByteOrder;
use crate::ProtoError;

fn run(mut f: Box<dyn Framer>, stream: &[u8], split: &[usize]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    for &s in split.iter().chain(std::iter::once(&stream.len())) {
        out.extend(f.push(&stream[at..s]).unwrap());
        at = s;
    }
    out
}

/// The frames are the same for a split at every position and for one byte at a time.
fn every_split(make: impl Fn() -> Box<dyn Framer>, stream: &[u8], want: &[&[u8]]) {
    let want: Vec<Vec<u8>> = want.iter().map(|w| w.to_vec()).collect();
    assert_eq!(run(make(), stream, &[]), want);
    for i in 0..=stream.len() {
        assert_eq!(run(make(), stream, &[i]), want, "split at {i}");
    }
    let each: Vec<usize> = (1..stream.len()).collect();
    assert_eq!(run(make(), stream, &each), want);
}

#[test]
fn terminator_frames_do_not_depend_on_the_split() {
    let make = || Box::new(TerminatorFramer::new("t", b"\r\n".to_vec(), 16)) as Box<dyn Framer>;
    every_split(make, b"AB\r\nC\r\n\r\n", &[b"AB\r\n", b"C\r\n", b"\r\n"]);
}

#[test]
fn a_multi_byte_terminator_split_across_pushes_is_found() {
    let mut f = TerminatorFramer::new("t", b"\r\n".to_vec(), 16);
    assert!(f.push(b"AB\r").unwrap().is_empty());
    assert_eq!(f.pending(), b"AB\r");
    assert_eq!(f.push(b"\nX").unwrap(), vec![b"AB\r\n".to_vec()]);
    assert_eq!((f.pending(), f.pending_len()), (&b"X"[..], 1));
}

#[test]
fn length_frames_in_every_width_and_order() {
    for (width, order, len) in [
        (1, ByteOrder::Be, vec![2u8]),
        (2, ByteOrder::Be, vec![0, 2]),
        (2, ByteOrder::Le, vec![2, 0]),
        (4, ByteOrder::Be, vec![0, 0, 0, 2]),
        (4, ByteOrder::Le, vec![2, 0, 0, 0]),
    ] {
        // header byte, length field, `value` data bytes, one trailer byte: adjust = 1 + width + 1 - ... = total - value
        let mut frame = vec![0x41];
        frame.extend(&len);
        frame.extend([9, 8, 0x55]);
        let adjust = (frame.len() - 2) as i64;
        let mut two = frame.clone();
        two.extend(&frame);
        let make = move || {
            Box::new(LengthFramer::new("l", 1, width, order, adjust, 32)) as Box<dyn Framer>
        };
        every_split(make, &two, &[&frame, &frame]);
    }
}

#[test]
fn fixed_frames_and_the_size_override() {
    let make = || Box::new(FixedFramer::new("f", 3)) as Box<dyn Framer>;
    every_split(make, &[1, 2, 3, 4, 5, 6], &[&[1, 2, 3], &[4, 5, 6]]);
    let mut f = FixedFramer::new("f", 3);
    f.set_size(2);
    assert_eq!(f.push(&[1, 2, 3]).unwrap(), vec![vec![1, 2]]);
    assert_eq!(f.pending_len(), 1);
    // other kinds ignore the override
    let mut t = TerminatorFramer::new("t", vec![b'\n'], 8);
    t.set_size(1);
    assert_eq!(t.push(b"ab\n").unwrap().len(), 1);
}

#[test]
fn an_overlong_frame_is_an_error_with_the_stream_offset() {
    let mut t = TerminatorFramer::new("t", vec![b'\n'], 4);
    assert_eq!(t.push(b"ab\n").unwrap().len(), 1);
    let e = t.push(b"abcdef").unwrap_err();
    assert_eq!(
        e,
        ProtoError::Framing {
            step: "t".into(),
            offset: 3,
            message: "frame longer than 4 bytes".into()
        }
    );
    assert!(e.to_string().contains("offset 3"));
    assert_eq!(t.pending_len(), 0);
    // a terminator found too late is just as long
    let mut t = TerminatorFramer::new("t", vec![b'\n'], 3);
    assert!(t.push(b"abcd\n").is_err());

    let mut l = LengthFramer::new("l", 0, 1, ByteOrder::Be, 1, 8);
    let e = l.push(&[200, 1]).unwrap_err();
    assert!(matches!(e, ProtoError::Framing { offset: 0, .. }));
    // a length that does not even cover the header
    let mut l = LengthFramer::new("l", 0, 2, ByteOrder::Be, 0, 8);
    assert!(l.push(&[0, 1]).is_err());
    let mut l = LengthFramer::new("l", 0, 4, ByteOrder::Be, 0, 8);
    assert!(l.push(&[255, 255, 255, 255]).is_err());
}

#[test]
fn an_incomplete_frame_is_buffered_and_reported() {
    let mut l = LengthFramer::new("l", 1, 1, ByteOrder::Be, 3, 16);
    assert!(l.push(&[0x41]).unwrap().is_empty());
    assert!(l.push(&[2, 7]).unwrap().is_empty());
    assert_eq!((l.pending(), l.pending_len()), (&[0x41, 2, 7][..], 3));
}
