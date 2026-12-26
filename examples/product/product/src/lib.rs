//! The product of the worked example: a static list of packs, built into a [`Kit`] (SPEC R7.7). A real product adds
//! its command line, its bindings or its UI on top of this one value.

use rigpack_codec::Kit;
use toyexample::TOYEXAMPLE;

/// The kit of the product: one pack. Nothing is loaded at run time.
pub static KIT: Kit = Kit::new(&[&TOYEXAMPLE]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kit_validates() {
        KIT.validate().expect("the kit of the product is valid");
    }

    #[test]
    fn the_kit_holds_the_pack() {
        assert!(KIT.pack("toyexample").is_some());
    }
}
