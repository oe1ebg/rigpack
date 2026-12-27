//! The fixed padded framing (schema 0.3.18, P38): the loader checks, build, parse, the stream framer and a machine.

use serde_json::{json, Value};

use crate::fixed_padded::{Coverage, FixedPadded};
use crate::framer::framer_for;
use crate::machine::AnswerError;
use crate::testkit::{demo_json, sum, DemoHooks, DemoRadio, Fault};
use crate::{
    Action, Block, BlockClone, BlockHooks, FramingKind, Machine, Outcome, ProtoError, Protocol,
    Reason,
};

fn framing(coverage: &str) -> Value {
    json!({
        "key": "blk", "kind": "fixed_padded", "size": 8, "length_offset": 1, "length_width": 1,
        "byte_order": "be", "adjust": 2, "pad_byte": "5a",
        "checksum": {"kind": "sum8", "start": 0, "coverage": coverage},
        "evidence": "?", "source": ["capture"]
    })
}

fn doc(coverage: &str) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.18");
    v["framings"][1] = framing(coverage);
    v
}

fn of(v: &Value) -> FixedPadded {
    let p = Protocol::from_value(v).unwrap();
    FixedPadded::from_def(p.framing("blk").unwrap()).unwrap()
}

fn pad(coverage: &str) -> FixedPadded {
    of(&doc(coverage))
}

fn refused(edit: impl FnOnce(&mut Value)) -> String {
    let mut v = doc("padded");
    edit(&mut v);
    Protocol::from_value(&v).unwrap_err().to_string()
}

#[test]
fn a_valid_framing_loads_and_gets_the_fixed_padded_framer() {
    let p = Protocol::from_value(&doc("padded")).unwrap();
    assert!(matches!(
        p.framing("blk").unwrap().kind,
        FramingKind::FixedPadded(d) if d.size == 8 && d.pad_byte == 0x5a
    ));
    let mut f = framer_for(p.framing("blk").unwrap());
    let frame = pad("padded").build(&[0x41, 0, 9]).unwrap();
    assert_eq!(f.push(&frame).unwrap(), vec![frame]);
    assert_eq!(
        crate::timing::largest_answer(&p.framing("blk").unwrap().kind),
        8
    );
}

#[test]
fn the_framing_needs_schema_0_3_18() {
    let e = refused(|v| v["schema_version"] = json!("0.3.17"));
    assert!(e.contains("blk") && e.contains("0.3.18"), "{e}");
}

#[test]
fn the_length_field_and_the_checksum_start_are_checked_once() {
    for (offset, width) in [(7, 1), (6, 2), (9, 1)] {
        let e = refused(|v| {
            v["framings"][1]["length_offset"] = json!(offset);
            v["framings"][1]["length_width"] = json!(width);
        });
        assert!(e.starts_with("blk:") && e.contains("length field"), "{e}");
    }
    for start in [-1, 3] {
        let e = refused(|v| v["framings"][1]["checksum"]["start"] = json!(start));
        assert!(e.starts_with("blk:") && e.contains("checksum start"), "{e}");
    }
    let mut v = doc("padded");
    v["framings"][1]["checksum"]["start"] = json!(2);
    assert!(Protocol::from_value(&v).is_ok());
}

#[test]
fn the_schema_refuses_bad_members() {
    let edits: [fn(&mut Value); 7] = [
        |v| v["framings"][1]["pad_byte"] = json!("5a5a"),
        |v| v["framings"][1]["pad_byte"] = json!("zz"),
        |v| v["framings"][1]["checksum"]["kind"] = json!("crc8"),
        // the padded framing keeps sum8 only: the kinds of schema 1.2.0 are no option here
        |v| v["framings"][1]["checksum"]["kind"] = json!("ones16"),
        |v| v["framings"][1]["checksum"]["kind"] = json!("inv_sum8_plus"),
        |v| v["framings"][1]["extra"] = json!(1),
        |v| v["framings"][1]["length_width"] = json!(3),
    ];
    for edit in edits {
        let e = refused(edit);
        assert!(e.contains("protocol.json"), "{e}");
    }
}

#[test]
fn a_padded_build_fills_the_length_the_padding_and_the_checksum() {
    let f = pad("padded");
    let frame = f.build(&[0x41, 0xff, 1, 2]).unwrap();
    assert_eq!(frame.len(), 8);
    assert_eq!(frame[1], 2); // valid length 4, adjust 2
    assert_eq!(&frame[4..7], &[0x5a; 3]);
    assert_eq!(frame[7], sum(&frame[..7]));
    assert_eq!(f.size(), 8);
    assert_eq!(f.key(), "blk");
    assert_eq!(f.coverage(), Coverage::Padded);
}

#[test]
fn an_unpadded_build_sums_only_the_valid_bytes() {
    let f = pad("unpadded");
    let frame = f.build(&[0x41, 0, 1, 2]).unwrap();
    assert_eq!(&frame[4..7], &[0x5a; 3]);
    assert_eq!(frame[7], sum(&frame[..4]));
    assert_ne!(frame[7], sum(&frame[..7]));
}

#[test]
fn build_then_parse_round_trips_with_the_declared_variant() {
    for (c, v) in [
        ("padded", Coverage::Padded),
        ("unpadded", Coverage::Unpadded),
    ] {
        let f = pad(c);
        for valid in [vec![0x41, 0], vec![0x41, 0, 1, 2, 3, 4, 5]] {
            let frame = f.build(&valid).unwrap();
            let got = f.parse(&frame).unwrap();
            assert_eq!(got.variant, v);
            assert_eq!(
                got.valid,
                [valid[0], valid.len() as u8 - 2]
                    .iter()
                    .chain(&valid[2..])
                    .copied()
                    .collect::<Vec<u8>>()
            );
        }
    }
}

#[test]
fn build_refuses_what_does_not_fit_naming_the_key() {
    let f = pad("padded");
    for valid in [vec![0u8; 8], vec![0u8; 1]] {
        let e = f.build(&valid).unwrap_err();
        assert!(
            matches!(&e, ProtoError::Framing { step, .. } if step == "blk"),
            "{e}"
        );
    }
    let mut v = doc("padded");
    v["framings"][1]["adjust"] = json!(100);
    assert!(of(&v).build(&[0u8; 4]).is_err());
    v["framings"][1]["adjust"] = json!(-300);
    assert!(of(&v).build(&[0u8; 4]).is_err());
}

#[test]
fn parse_accepts_either_variant_and_reports_the_one_that_verified() {
    let padded = pad("padded").build(&[0x41, 0, 1, 2]).unwrap();
    let unpadded = pad("unpadded").build(&[0x41, 0, 1, 2]).unwrap();
    assert_ne!(padded[7], unpadded[7]);
    for f in [pad("padded"), pad("unpadded")] {
        assert_eq!(f.parse(&padded).unwrap().variant, Coverage::Padded);
        assert_eq!(f.parse(&unpadded).unwrap().variant, Coverage::Unpadded);
        assert_eq!(f.parse(&padded).unwrap().valid, padded[..4].to_vec());
    }
}

#[test]
fn the_strict_check_takes_only_the_declared_coverage_and_pure_padding() {
    for (declared, other) in [("padded", "unpadded"), ("unpadded", "padded")] {
        let f = pad(declared);
        let frame = f.build(&[0x41, 0, 1, 2]).unwrap();
        assert_eq!(f.strict_valid(&frame), Some(&frame[..4]));
        // the other coverage's checksum is refused (the pad byte makes the two differ)
        let wrong = pad(other).build(&[0x41, 0, 1, 2]).unwrap();
        assert_ne!(wrong[7], frame[7]);
        assert_eq!(f.strict_valid(&wrong), None);
        // a changed pad byte with the checksum recomputed is refused
        let mut bad = frame.clone();
        bad[5] = 0x00;
        let end = if declared == "padded" { 7 } else { 4 };
        bad[7] = bad[..end].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        assert_eq!(f.strict_valid(&bad), None);
        // a wrong size, a bad length and a bad checksum are refused
        assert_eq!(f.strict_valid(&frame[..7]), None);
        assert_eq!(f.strict_valid(&[frame.clone(), vec![0]].concat()), None);
        let mut long = frame.clone();
        long[1] = 200;
        assert_eq!(f.strict_valid(&long), None);
        let mut sum = frame.clone();
        sum[7] ^= 1;
        assert_eq!(f.strict_valid(&sum), None);
    }
}

#[test]
fn when_both_checksums_verify_the_declared_one_is_reported() {
    // pad byte 00: the padding sums to zero, so both coverages agree
    for (c, v) in [
        ("padded", Coverage::Padded),
        ("unpadded", Coverage::Unpadded),
    ] {
        let mut d = doc(c);
        d["framings"][1]["pad_byte"] = json!("00");
        let f = of(&d);
        let frame = f.build(&[0x41, 0, 1, 2]).unwrap();
        assert_eq!(f.parse(&frame).unwrap().variant, v);
    }
}

#[test]
fn parse_refuses_a_bad_checksum_or_length_and_a_wrong_size() {
    let f = pad("padded");
    let mut frame = f.build(&[0x41, 0, 1, 2]).unwrap();
    frame[7] ^= 1;
    let e = f.parse(&frame).unwrap_err();
    assert!(
        matches!(&e, ProtoError::Checksum { step, offset: 0, .. } if step == "blk"),
        "{e}"
    );
    for len in [6u8, 200, 255] {
        let mut frame = f.build(&[0x41, 0, 1, 2]).unwrap();
        frame[1] = len;
        let e = f.parse(&frame).unwrap_err();
        assert!(
            matches!(&e, ProtoError::Framing { step, .. } if step == "blk"),
            "{e}"
        );
    }
    assert!(f.parse(&[0u8; 7]).is_err());
    let g = FixedPadded::from_def(&crate::FramingDef {
        key: "k".into(),
        kind: FramingKind::FixedSize { size: 1 },
    });
    assert!(matches!(g, Err(ProtoError::Spec { step, .. }) if step == "k"));
}

#[test]
fn the_stream_framer_cuts_frames_whatever_the_pushes() {
    let a = pad("padded").build(&[0x41, 0, 1]).unwrap();
    let b = pad("unpadded").build(&[0x41, 0, 2, 3]).unwrap();
    let stream: Vec<u8> = a.iter().chain(&b).copied().collect();
    let p = Protocol::from_value(&doc("padded")).unwrap();
    let make = || framer_for(p.framing("blk").unwrap());
    let mut whole = make();
    assert_eq!(whole.push(&stream).unwrap(), vec![a.clone(), b.clone()]);
    let mut each = make();
    let mut got = Vec::new();
    for byte in &stream {
        got.extend(each.push(&[*byte]).unwrap());
    }
    assert_eq!(got, vec![a, b]);
    let mut short = make();
    assert!(short.push(&stream[..7]).unwrap().is_empty());
    assert_eq!(short.pending_len(), 7);
}

#[test]
fn a_refused_frame_names_the_offset_and_the_key_and_empties_the_buffer() {
    let good = pad("padded").build(&[0x41, 0, 1]).unwrap();
    let mut bad = good.clone();
    bad[7] ^= 1;
    let mut stream = good.clone();
    stream.extend(&bad);
    stream.extend([1, 2, 3]);
    let p = Protocol::from_value(&doc("padded")).unwrap();
    let mut fr = framer_for(p.framing("blk").unwrap());
    let e = fr.push(&stream).unwrap_err();
    assert!(
        matches!(&e, ProtoError::Checksum { step, offset: 8, .. } if step == "blk"),
        "{e}"
    );
    assert_eq!(fr.pending_len(), 0);
    let mut worse = good.clone();
    worse[1] = 250;
    let mut fr = framer_for(p.framing("blk").unwrap());
    let e = fr.push(&worse).unwrap_err();
    assert!(
        matches!(&e, ProtoError::Framing { step, offset: 0, .. } if step == "blk"),
        "{e}"
    );
    assert_eq!(fr.pending_len(), 0);
}

// ---------------------------------------------------------------------------------------------------- machine

/// The demo hooks with a read answer in the fixed padded framing.
struct PadHooks(FixedPadded);

impl BlockHooks for PadHooks {
    fn ident_request(&self) -> Vec<u8> {
        DemoHooks.ident_request()
    }
    fn check_ident(&self, a: &[u8]) -> Result<(), AnswerError> {
        DemoHooks.check_ident(a)
    }
    fn read_request(&self, b: &Block) -> Vec<u8> {
        DemoHooks.read_request(b)
    }
    fn read_answer(&self, b: &Block, a: &[u8]) -> Result<Vec<u8>, AnswerError> {
        let got = self.0.parse(a).map_err(|_| AnswerError::Checksum)?;
        let data = got.valid[2..].to_vec();
        if data.len() == b.length {
            Ok(data)
        } else {
            Err(AnswerError::Unexpected)
        }
    }
    fn write_frame(&self, b: &Block, d: &[u8]) -> Vec<u8> {
        DemoHooks.write_frame(b, d)
    }
    fn check_write_ack(&self, b: &Block, a: &[u8]) -> Result<(), AnswerError> {
        DemoHooks.check_write_ack(b, a)
    }
}

/// Run the read against a radio that answers blocks in the fixed padded framing, alternating the two variants;
/// block `bad` (if any) has a wrong checksum.
fn run(bad: Option<usize>, chunk: usize) -> Vec<Action> {
    let image: Vec<u8> = (0..10).collect();
    let mut radio = DemoRadio::new(image, Fault::None);
    let p = Protocol::from_value(&doc("padded")).unwrap();
    let mut m = BlockClone::read(&p, "demo_read", PadHooks(pad("padded"))).unwrap();
    let mut batch = m.start(0);
    let mut all = batch.clone();
    let mut now = 0;
    let mut n = 0;
    loop {
        if matches!(all.last(), Some(Action::Done(_) | Action::Failed(_))) {
            return all;
        }
        let frame = batch
            .iter()
            .rev()
            .find_map(|a| match a {
                Action::Send(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap();
        let mut reply = radio.reply(&frame);
        if frame[0] == 0x52 {
            let valid = &reply[..reply.len() - 1];
            let variant = if n % 2 == 0 { "padded" } else { "unpadded" };
            reply = pad(variant).build(valid).unwrap();
            if bad == Some(n) {
                reply[7] ^= 1;
            }
            n += 1;
        }
        batch = Vec::new();
        for part in reply.chunks(chunk) {
            now += 1;
            batch.extend(m.feed(part, now));
        }
        all.extend(batch.clone());
    }
}

#[test]
fn a_machine_step_with_the_framing_takes_either_variant() {
    for chunk in [1, 3, 64] {
        let a = run(None, chunk);
        assert!(
            matches!(a.last(), Some(Action::Done(Outcome::Image(i))) if *i == (0..10).collect::<Vec<u8>>()),
            "{a:?}"
        );
    }
}

#[test]
fn an_answer_that_verifies_under_neither_coverage_ends_the_run_with_checksum() {
    let a = run(Some(1), 64);
    let Some(Action::Failed(f)) = a.last() else {
        panic!("{a:?}")
    };
    assert_eq!(f.reason, Reason::Checksum);
    assert_eq!((f.step.as_str(), f.address), ("read_block", Some(4)));
}
