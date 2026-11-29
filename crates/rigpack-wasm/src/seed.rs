//! The seed source of the WebAssembly binding (ADR 0033 WP5): the host's Web Crypto `getRandomValues` (a browser, a
//! worker or Node). A kit that has a source of its own keeps it; there is no fallback to a weak value: a host without
//! Web Crypto refuses the build that needs a fresh seed.

use js_sys::{Function, Reflect, Uint8Array};
use rigpack_codec::SeedSource;
use wasm_bindgen::{JsCast, JsValue};

/// `crypto.getRandomValues` of the global object.
#[derive(Debug)]
pub struct WebCryptoSeeds;

/// `getRandomValues` takes at most this many bytes per call.
const CHUNK: usize = 65_536;

impl SeedSource for WebCryptoSeeds {
    fn fill(&self, out: &mut [u8]) -> Result<(), String> {
        let missing = || "the host has no Web Crypto getRandomValues".to_owned();
        let crypto =
            Reflect::get(&js_sys::global(), &JsValue::from_str("crypto")).map_err(|_| missing())?;
        if crypto.is_undefined() || crypto.is_null() {
            return Err(missing());
        }
        let get: Function = Reflect::get(&crypto, &JsValue::from_str("getRandomValues"))
            .map_err(|_| missing())?
            .dyn_into()
            .map_err(|_| missing())?;
        for chunk in out.chunks_mut(CHUNK) {
            let array = Uint8Array::new_with_length(chunk.len() as u32);
            get.call1(&crypto, &array)
                .map_err(|_| "getRandomValues failed".to_owned())?;
            array.copy_to(chunk);
        }
        Ok(())
    }
}

/// The source that the binding gives a kit without one.
pub static WEB_CRYPTO_SEEDS: WebCryptoSeeds = WebCryptoSeeds;
