//! Pack options for export and import (ADR 0047): a pack declares them in code, the kit checks what the caller
//! gives and hands the format one value for every declared option.

use std::collections::BTreeMap;

use rigpack_spec::{Error, Result};

/// The values of pack options by name: what a caller gives, and, filled with the defaults, what a format reads.
pub type PackOptions = BTreeMap<String, String>;

/// One option that a pack declares (see `Pack::options`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackOption {
    /// A lower-case key.
    pub name: &'static str,
    /// The allowed values: lower-case keys, not empty, no value twice.
    pub values: &'static [&'static str],
    /// The value when the caller gives none. One of `values`.
    pub default: &'static str,
    /// What the option does, in one short sentence.
    pub description: &'static str,
}

fn is_key(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Refuse a malformed declaration of the pack `pack`.
pub(crate) fn check_declarations(pack: &str, declared: &[PackOption]) -> Result<()> {
    for (i, o) in declared.iter().enumerate() {
        let bad = |why: String| {
            Err(Error::Spec(format!(
                "pack {pack}: option {:?}: {why}",
                o.name
            )))
        };
        if !is_key(o.name) {
            return bad("the name is not a lower-case key".into());
        }
        if declared[..i].iter().any(|p| p.name == o.name) {
            return bad("is declared twice".into());
        }
        if o.values.is_empty() {
            return bad("has no values".into());
        }
        for (j, v) in o.values.iter().enumerate() {
            if !is_key(v) {
                return bad(format!("the value {v:?} is not a lower-case key"));
            }
            if o.values[..j].contains(v) {
                return bad(format!("the value {v:?} is listed twice"));
            }
        }
        if !o.values.contains(&o.default) {
            return bad(format!(
                "the default {:?} is not one of the values",
                o.default
            ));
        }
    }
    Ok(())
}

/// Check `given` against the declaration of the pack `pack` and fill in the defaults.
pub(crate) fn resolve(
    pack: &str,
    declared: &[PackOption],
    given: &PackOptions,
) -> Result<PackOptions> {
    for (name, value) in given {
        let Some(o) = declared.iter().find(|o| o.name == name) else {
            return Err(Error::Request(format!(
                "pack {pack} has no option {name:?}"
            )));
        };
        if !o.values.contains(&value.as_str()) {
            return Err(Error::Request(format!(
                "option {name:?} of pack {pack} does not allow the value {value:?} (allowed: {})",
                o.values.join(", ")
            )));
        }
    }
    Ok(declared
        .iter()
        .map(|o| {
            let value = given.get(o.name).map_or(o.default, String::as_str);
            (o.name.to_owned(), value.to_owned())
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn opt(
        name: &'static str,
        values: &'static [&'static str],
        default: &'static str,
    ) -> PackOption {
        PackOption {
            name,
            values,
            default,
            description: "d",
        }
    }

    fn given(pairs: &[(&str, &str)]) -> PackOptions {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_malformed_declaration_is_refused_and_names_pack_and_option() {
        let ok = opt("mode", &["a", "b"], "a");
        check_declarations("pk", &[ok]).unwrap();
        check_declarations("pk", &[]).unwrap();
        for bad in [
            vec![ok, ok],
            vec![opt("mode", &["a"], "b")],
            vec![opt("mode", &[], "a")],
            vec![opt("mode", &["a", "a"], "a")],
            vec![opt("Mode", &["a"], "a")],
            vec![opt("mode", &["A"], "A")],
        ] {
            let e = check_declarations("pk", &bad).unwrap_err().to_string();
            assert!(e.contains("pk") && e.contains(bad[0].name), "{e}");
        }
    }

    #[test]
    fn the_defaults_fill_what_the_caller_left_out() {
        let d = [opt("mode", &["a", "b"], "a"), opt("x", &["y"], "y")];
        assert_eq!(
            resolve("pk", &d, &given(&[])).unwrap(),
            given(&[("mode", "a"), ("x", "y")])
        );
        assert_eq!(
            resolve("pk", &d, &given(&[("mode", "b")])).unwrap(),
            given(&[("mode", "b"), ("x", "y")])
        );
    }

    #[test]
    fn an_unknown_option_and_a_refused_value_are_request_errors() {
        let d = [opt("mode", &["a", "b"], "a")];
        let e = resolve("pk", &d, &given(&[("colour", "red")])).unwrap_err();
        assert!(matches!(e, Error::Request(_)));
        assert!(e.to_string().contains("colour") && e.to_string().contains("pk"));
        let e = resolve("pk", &d, &given(&[("mode", "c")])).unwrap_err();
        for part in ["mode", "\"c\"", "a, b"] {
            assert!(e.to_string().contains(part), "{e}");
        }
        assert!(resolve("pk", &[], &given(&[("mode", "a")])).is_err());
    }
}
