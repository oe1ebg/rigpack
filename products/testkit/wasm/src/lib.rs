//! The test product of the WebAssembly binding (ADR 0025): the synthetic packs toyclone and toypacket, and toypacket's
//! Bluetooth-only variant toypacketble, behind `rigpack-wasm`, built into the package `rigpack-js` with wasm-pack. Never released.
//!
//! The module holds one static kit and hands it to the binding when it is instantiated. No function, environment
//! variable, file or JavaScript argument supplies a pack, a spec or a rule.

use rigpack_codec::Kit;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::{TpBleGate, TpGate, TOYPACKET, TOYPACKET_BLE};
use rigpack_wasm::RadioEntry;
use wasm_bindgen::prelude::wasm_bindgen;

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET, &TOYPACKET_BLE]);

/// The radios of the product: made only with `RadioEntry::of`, so each id is its pack type's.
static RADIOS: [RadioEntry; 3] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
    RadioEntry::of::<TpBleGate>(rigpack_pack_toypacket::driver::expected_identity),
];

/// Runs when the module is instantiated. wasm-bindgen also exports it to JavaScript; its TypeScript declaration is left out
/// (it is the module's own hook, not part of the package's API, and calling it again changes nothing).
#[wasm_bindgen(start, skip_typescript)]
fn start() {
    // (a second, different kit is refused by the binding; this one is the only kit of the module)
    let _ = rigpack_wasm::init(&KIT);
    let _ = rigpack_wasm::register_radios("rigpack-testkit", &RADIOS);
}
