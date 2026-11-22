//! The kit match kinds of a gate entry (ADR 0012): `literal`, `regex` (the portable subset) and `structured`, and
//! their evaluation. The compiled forms are built only by the rules loader from the pack's compiled-in dictionary.

use std::collections::BTreeMap;

use regex::bytes::Regex;

use super::layout::{FieldValue, FrameView, Layout};

/// A value of an `equals` or `one_of` predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scalar {
    Int(i128),
    Text(String),
}

impl Scalar {
    fn is(&self, v: Option<&FieldValue>) -> bool {
        match (self, v) {
            (Scalar::Int(want), Some(FieldValue::Int(got))) => i128::from(*got) == *want,
            (Scalar::Text(want), Some(FieldValue::Text(got))) => got == want,
            _ => false,
        }
    }
}

/// A predicate of a structured matcher.
#[derive(Debug, Clone)]
pub(crate) enum Pred {
    Equals(String, Scalar),
    OneOf(String, Vec<Scalar>),
    Range(String, u64, u64),
    Address {
        address: String,
        length: String,
        lo: u64,
        hi: u64,
        bound: Option<String>,
    },
    FrameLength(u64, u64),
    PayloadLength(u64, u64),
    Payload(String, Vec<Pred>),
}

/// A compiled match.
#[derive(Debug, Clone)]
pub(crate) enum Matcher {
    Literal(Vec<u8>),
    Regex(Regex),
    Structured(String, Vec<Pred>),
}

/// The outcome of a match: no match, a match, or a match that only a session bound refuses (its name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verdict<'a> {
    No,
    Yes,
    Bound(&'a str),
}

/// The run-time view a matcher needs: the layouts of the dictionary and the session bounds.
pub(crate) struct Env<'a> {
    pub layouts: &'a BTreeMap<String, Layout>,
    pub bounds: &'a BTreeMap<String, u64>,
}

impl Matcher {
    /// The verdict for `frame`, and the frame as the entry's layout reads it (for a refinement).
    pub(crate) fn eval<'f, 's>(
        &'s self,
        frame: &'f [u8],
        env: &Env<'s>,
    ) -> (Verdict<'s>, FrameView<'f>) {
        match self {
            Matcher::Literal(b) => (yes_if(frame == b.as_slice()), FrameView::plain(frame)),
            Matcher::Regex(r) => (yes_if(r.is_match(frame)), FrameView::plain(frame)),
            Matcher::Structured(layout, preds) => {
                match where_all(&env.layouts[layout], preds, frame, env) {
                    Some((v, view)) => (v, view),
                    None => (Verdict::No, FrameView::plain(frame)),
                }
            }
        }
    }
}

fn yes_if(b: bool) -> Verdict<'static> {
    if b {
        Verdict::Yes
    } else {
        Verdict::No
    }
}

/// Parse `frame` with `layout` and evaluate every predicate: `None` when the frame does not parse.
fn where_all<'f, 's>(
    layout: &Layout,
    preds: &'s [Pred],
    frame: &'f [u8],
    env: &Env<'s>,
) -> Option<(Verdict<'s>, FrameView<'f>)> {
    let view = layout.parse(frame)?;
    let mut out = Verdict::Yes;
    for p in preds {
        match pred(p, &view, env) {
            Verdict::No => return Some((Verdict::No, view)),
            Verdict::Bound(b) if out == Verdict::Yes => out = Verdict::Bound(b),
            _ => {}
        }
    }
    Some((out, view))
}

fn pred<'s>(p: &'s Pred, view: &FrameView<'_>, env: &Env<'s>) -> Verdict<'s> {
    match p {
        Pred::Equals(f, want) => yes_if(want.is(view.field(f))),
        Pred::OneOf(f, any) => yes_if(any.iter().any(|w| w.is(view.field(f)))),
        Pred::Range(f, lo, hi) => yes_if(view.int(f).is_some_and(|v| *lo <= v && v <= *hi)),
        Pred::Address {
            address,
            length,
            lo,
            hi,
            bound,
        } => {
            let (Some(start), Some(n)) = (view.int(address), view.int(length)) else {
                return Verdict::No;
            };
            let end = start.saturating_add(n);
            if start < *lo || end > *hi {
                return Verdict::No;
            }
            match bound {
                Some(b) if env.bounds.get(b).is_none_or(|cap| end > *cap) => Verdict::Bound(b),
                _ => Verdict::Yes,
            }
        }
        Pred::FrameLength(lo, hi) => yes_if((*lo..=*hi).contains(&(view.bytes().len() as u64))),
        Pred::PayloadLength(lo, hi) => yes_if(
            view.payload()
                .is_some_and(|p| (*lo..=*hi).contains(&(p.len() as u64))),
        ),
        Pred::Payload(inner, preds) => {
            let payload = view.payload().unwrap_or_default();
            match where_all(&env.layouts[inner], preds, payload, env) {
                Some((v, _)) => v,
                None => Verdict::No,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- portable regex

const ESCAPABLE: &[u8] = b".^$*+?()[]{}|\\-/";
const MAX_COUNT: usize = 1000;

/// A recursive-descent check of the portable regex subset (the same grammar as `tools/protocol_gate.py`).
struct Portable<'a> {
    p: &'a [u8],
    i: usize,
}

type Check<T> = std::result::Result<T, String>;

impl Portable<'_> {
    fn peek(&self) -> Option<u8> {
        self.p.get(self.i).copied()
    }

    fn take(&mut self) -> Option<u8> {
        let c = self.peek();
        self.i += 1;
        c
    }

    fn fail<T>(&self, message: &str) -> Check<T> {
        Err(format!("{message} at offset {}", self.i))
    }

    fn parse(&mut self) -> Check<()> {
        if !self.p.iter().all(|c| (b' '..=b'~').contains(c)) {
            return self.fail("only printable ASCII (write other bytes as \\xHH)");
        }
        self.alternation()?;
        if self.i < self.p.len() {
            return self.fail("unbalanced )");
        }
        Ok(())
    }

    fn alternation(&mut self) -> Check<()> {
        self.sequence()?;
        while self.peek() == Some(b'|') {
            self.take();
            self.sequence()?;
        }
        Ok(())
    }

    fn sequence(&mut self) -> Check<()> {
        while !matches!(self.peek(), None | Some(b'|' | b')')) {
            self.atom()?;
            self.quantifier()?;
        }
        Ok(())
    }

    fn atom(&mut self) -> Check<()> {
        match self.take() {
            Some(b'(') => {
                if self.peek() == Some(b'?') {
                    self.take();
                    if self.take() != Some(b':') {
                        return self.fail("only (?: groups (no lookaround, flags or named groups)");
                    }
                }
                self.alternation()?;
                if self.take() != Some(b')') {
                    return self.fail("missing )");
                }
            }
            Some(b'[') => self.class()?,
            Some(b'\\') => {
                self.escape()?;
            }
            Some(b'^' | b'$') => {
                return self.fail("anchors are not portable (the match is always the whole frame)")
            }
            Some(b'*' | b'+' | b'?' | b'{') => return self.fail("a quantifier without an atom"),
            Some(c @ (b']' | b'}')) => return self.fail(&format!("unescaped {}", c as char)),
            _ => {}
        }
        Ok(())
    }

    /// The character an escape stands for; `None` for `\d`.
    fn escape(&mut self) -> Check<Option<u8>> {
        match self.take() {
            Some(b'x') => {
                let h = self.p.get(self.i..self.i + 2).unwrap_or_default();
                if h.len() != 2 || !h.iter().all(u8::is_ascii_hexdigit) {
                    return self.fail("\\x needs two hex digits");
                }
                self.i += 2;
                Ok(Some(h.iter().fold(0, |a, &d| {
                    a * 16 + (d as char).to_digit(16).unwrap_or(0) as u8
                })))
            }
            Some(b'n') => Ok(Some(b'\n')),
            Some(b'r') => Ok(Some(b'\r')),
            Some(b't') => Ok(Some(b'\t')),
            Some(b'd') => Ok(None),
            Some(c) if ESCAPABLE.contains(&c) => Ok(Some(c)),
            c => self.fail(&format!(
                "the escape \\{} is not portable",
                c.map_or(String::new(), |c| (c as char).to_string())
            )),
        }
    }

    fn quantifier(&mut self) -> Check<()> {
        match self.peek() {
            Some(b'*' | b'+' | b'?') => {
                self.take();
            }
            Some(b'{') => {
                self.take();
                let n = self.count()?;
                let mut m = Some(n);
                if self.peek() == Some(b',') {
                    self.take();
                    m = if self.peek() == Some(b'}') {
                        None
                    } else {
                        Some(self.count()?)
                    };
                }
                if self.take() != Some(b'}') {
                    return self.fail("a bad {n,m}");
                }
                if m.is_some_and(|m| m < n) {
                    return self.fail("{n,m} with m < n");
                }
            }
            _ => return Ok(()),
        }
        if matches!(self.peek(), Some(b'*' | b'+' | b'?' | b'{')) {
            return self.fail("a repeated quantifier (lazy and possessive forms are not portable)");
        }
        Ok(())
    }

    fn count(&mut self) -> Check<usize> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let digits = &self.p[start..self.i];
        let n = digits
            .iter()
            .fold(0usize, |a, &d| a * 10 + usize::from(d - b'0'));
        if digits.is_empty() || digits.len() > 4 || n > MAX_COUNT {
            return self.fail(&format!("a count of 0 to {MAX_COUNT}"));
        }
        Ok(n)
    }

    fn class(&mut self) -> Check<()> {
        if self.peek() == Some(b'^') {
            self.take();
        }
        let mut first = true;
        while self.peek() != Some(b']') || first {
            let lo = self.class_char()?;
            first = false;
            if self.peek() == Some(b'-') {
                self.take();
                let hi = self.class_char()?;
                if !matches!((lo, hi), (Some(a), Some(b)) if a <= b) {
                    return self.fail("a bad class range");
                }
            }
        }
        self.take();
        Ok(())
    }

    fn class_char(&mut self) -> Check<Option<u8>> {
        match self.take() {
            None => self.fail("missing ]"),
            Some(b'\\') => self.escape(),
            Some(c) if b"[]^-&~".contains(&c) => {
                self.fail(&format!("{} in a class must be escaped", c as char))
            }
            Some(c) => Ok(Some(c)),
        }
    }
}

/// Check that `pattern` is in the portable subset and compile it for a whole-frame, Latin-1, dot-all match.
pub(crate) fn portable_regex(pattern: &str) -> Check<Regex> {
    Portable {
        p: pattern.as_bytes(),
        i: 0,
    }
    .parse()?;
    Regex::new(&format!("(?s-u)\\A(?:{pattern})\\z")).map_err(|e| e.to_string())
}
