//! The `usb` object of `protocol.json` (schema 0.3.0, ADR 0013): how a USB packet transport finds and talks to
//! the device. Sans-IO: this module only holds and checks the settings; `rigpack-io` opens the device.

use serde::Deserialize;
use serde_json::Value;

use crate::action::Millis;
use crate::error::{ProtoError, Result};

/// The vendor and product id a device is found by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct UsbMatch {
    /// The vendor id.
    pub vendor_id: u16,
    /// The product id.
    pub product_id: u16,
}

/// How often and how fast a device that went away is searched for again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Reenumeration {
    /// Number of searches (at least 1).
    pub attempts: u32,
    /// The wait before each search, in milliseconds.
    pub interval_ms: Millis,
}

/// One row of the interface and endpoint table (schema 0.3.19, capability P51): what one product id of the vendor id
/// looks like on the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct UsbLayout {
    /// The product id this row is for.
    pub product_id: u16,
    /// The interface to claim.
    pub interface: u8,
    /// The bulk OUT endpoint address (direction bit clear).
    pub endpoint_out: u8,
    /// The bulk IN endpoint address (direction bit set).
    pub endpoint_in: u8,
    /// A second IN endpoint address that the transport only observes; `None` observes nothing.
    #[serde(default)]
    pub observed_endpoint_in: Option<u8>,
}

/// The typed `usb` settings of a protocol.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UsbSettings {
    /// The device match.
    #[serde(rename = "match")]
    pub device: UsbMatch,
    /// The interface to claim.
    pub interface: u8,
    /// The bulk OUT endpoint address (direction bit clear).
    pub endpoint_out: u8,
    /// The bulk IN endpoint address (direction bit set).
    pub endpoint_in: u8,
    /// The size of the IN buffer in bytes (at least 1).
    pub in_buffer_size: usize,
    /// A second IN endpoint address that the transport only observes (schema 0.3.7, capability P36): its packets go
    /// to an observation log and never take part in the protocol. `None` means none.
    #[serde(default)]
    pub observed_endpoint_in: Option<u8>,
    /// The per-packet bridge header at the front of each IN packet, in bytes (schema 0.3.3, default 0): a
    /// packet-to-stream adapter strips it. The gate's loader refuses a value that is not below `in_buffer_size`.
    #[serde(default)]
    pub in_header_bytes: usize,
    /// The timeout of a send, in milliseconds.
    pub send_timeout_ms: Millis,
    /// The timeout of a receive, in milliseconds.
    pub recv_timeout_ms: Millis,
    /// Send a zero-length packet after an OUT transfer that is a non-zero multiple of the max packet size.
    #[serde(default)]
    pub zero_length_packets: bool,
    /// Reset the device once before the first send.
    #[serde(default)]
    pub reset_on_start: bool,
    /// Re-find the device after it went away; `None` means one search.
    #[serde(default)]
    pub reenumeration: Option<Reenumeration>,
    /// More product ids of the vendor id, each with its own interface and endpoints (schema 0.3.19, P51). The
    /// top-level interface and endpoints are the row of `match.product_id`. Empty means no more rows.
    #[serde(default)]
    pub layouts: Vec<UsbLayout>,
}

/// The schema version that introduced `observed_endpoint_in`.
const OBSERVED_SINCE: (u64, u64, u64) = (0, 3, 7);
/// The schema version that introduced `layouts`.
const LAYOUTS_SINCE: (u64, u64, u64) = (0, 3, 19);

fn refuse(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "usb".to_string(),
        message,
    }
}

impl UsbSettings {
    /// The settings of the optional `usb` key of a (schema-valid) `protocol.json` value: the direction bits and
    /// endpoint numbers of the two endpoints and the size of the IN buffer.
    pub(crate) fn from_protocol(v: &Value) -> Result<Option<UsbSettings>> {
        let Some(u) = v.get("usb") else {
            return Ok(None);
        };
        let s: UsbSettings =
            serde_json::from_value(u.clone()).map_err(|e| refuse(e.to_string()))?;
        if s.observed_endpoint_in.is_some()
            && crate::link::version_of(v).is_some_and(|x| x < OBSERVED_SINCE)
        {
            return Err(refuse(
                "observed_endpoint_in needs a schema_version of 0.3.7 or above".to_string(),
            ));
        }
        if !s.layouts.is_empty() && crate::link::version_of(v).is_some_and(|x| x < LAYOUTS_SINCE) {
            return Err(refuse(
                "usb.layouts needs a schema_version of 0.3.19 or above".to_string(),
            ));
        }
        s.check()?;
        s.check_layouts()?;
        Ok(Some(s))
    }

    /// The interface and endpoint table: the row of `match.product_id` (the top-level members) first, then one row
    /// per `layouts` entry.
    pub fn table(&self) -> Vec<UsbLayout> {
        let mut rows = vec![UsbLayout {
            product_id: self.device.product_id,
            interface: self.interface,
            endpoint_out: self.endpoint_out,
            endpoint_in: self.endpoint_in,
            observed_endpoint_in: self.observed_endpoint_in,
        }];
        rows.extend(self.layouts.iter().copied());
        rows
    }

    /// The product ids that have a row, the primary one first.
    pub fn product_ids(&self) -> Vec<u16> {
        self.table().iter().map(|r| r.product_id).collect()
    }

    /// The row of a product id, or `None` for a product id without a row.
    pub fn layout(&self, product_id: u16) -> Option<UsbLayout> {
        self.table()
            .into_iter()
            .find(|r| r.product_id == product_id)
    }

    /// The settings for one product id: that row's interface and endpoints with the shared members. `None` for a
    /// product id without a row. A row without `observed_endpoint_in` observes nothing.
    pub fn for_product(&self, product_id: u16) -> Option<UsbSettings> {
        let row = self.layout(product_id)?;
        let mut s = self.clone();
        s.device.product_id = row.product_id;
        s.interface = row.interface;
        s.endpoint_out = row.endpoint_out;
        s.endpoint_in = row.endpoint_in;
        s.observed_endpoint_in = row.observed_endpoint_in;
        s.layouts = Vec::new();
        Some(s)
    }

    fn check_layouts(&self) -> Result<()> {
        let mut seen: Vec<u16> = vec![self.device.product_id];
        for r in &self.layouts {
            let p = r.product_id;
            let at = format!("usb.layouts product_id {p}");
            if seen.contains(&p) {
                return Err(refuse(format!(
                    "{at}: the product id has a row already (match.product_id is the row of the top-level fields)"
                )));
            }
            seen.push(p);
            if r.endpoint_out & 0x80 != 0 || r.endpoint_out & 0x0f == 0 {
                return Err(refuse(format!(
                    "{at}: endpoint_out {:#04x} must be an OUT endpoint with a number in 1..15",
                    r.endpoint_out
                )));
            }
            if r.endpoint_in & 0x80 == 0 || r.endpoint_in & 0x0f == 0 {
                return Err(refuse(format!(
                    "{at}: endpoint_in {:#04x} must be an IN endpoint with a number in 1..15",
                    r.endpoint_in
                )));
            }
            if let Some(o) = r.observed_endpoint_in {
                if o & 0x80 == 0 || o & 0x0f == 0 {
                    return Err(refuse(format!(
                        "{at}: observed_endpoint_in {o:#04x} must be an IN endpoint with a number in 1..15"
                    )));
                }
                if o == r.endpoint_in {
                    return Err(refuse(format!(
                        "{at}: observed_endpoint_in {o:#04x} must differ from endpoint_in"
                    )));
                }
            }
        }
        Ok(())
    }

    fn check(&self) -> Result<()> {
        if self.endpoint_out & 0x80 != 0 {
            return Err(refuse(format!(
                "endpoint_out {:#04x} must have the direction bit clear",
                self.endpoint_out
            )));
        }
        if self.endpoint_in & 0x80 == 0 {
            return Err(refuse(format!(
                "endpoint_in {:#04x} must have the direction bit set",
                self.endpoint_in
            )));
        }
        for (name, e) in [
            ("endpoint_out", self.endpoint_out),
            ("endpoint_in", self.endpoint_in),
        ] {
            if e & 0x0f == 0 {
                return Err(refuse(format!(
                    "{name} {e:#04x} has an endpoint number outside 1..15"
                )));
            }
        }
        if let Some(o) = self.observed_endpoint_in {
            if o & 0x80 == 0 {
                return Err(refuse(format!(
                    "observed_endpoint_in {o:#04x} must have the direction bit set"
                )));
            }
            if o & 0x0f == 0 {
                return Err(refuse(format!(
                    "observed_endpoint_in {o:#04x} has an endpoint number outside 1..15"
                )));
            }
            if o == self.endpoint_in {
                return Err(refuse(format!(
                    "observed_endpoint_in {o:#04x} must differ from endpoint_in"
                )));
            }
        }
        if self.in_buffer_size == 0 {
            return Err(refuse("in_buffer_size must be at least 1".to_string()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A made-up usb object [?].
    fn usb() -> Value {
        json!({"match": {"vendor_id": 4660, "product_id": 22136}, "interface": 1, "endpoint_out": 2,
               "endpoint_in": 129, "in_buffer_size": 64, "in_header_bytes": 2, "send_timeout_ms": 500, "recv_timeout_ms": 300,
               "zero_length_packets": true, "reset_on_start": true,
               "reenumeration": {"attempts": 3, "interval_ms": 200}, "evidence": "?", "source": ["capture"]})
    }

    fn protocol(usb: Option<Value>) -> Value {
        let mut v = crate::testkit::demo_json();
        if let Some(u) = usb {
            v["usb"] = u;
        }
        v
    }

    fn refused(edit: impl FnOnce(&mut Value)) -> String {
        let mut u = usb();
        edit(&mut u);
        match crate::Protocol::from_value(&protocol(Some(u))).unwrap_err() {
            ProtoError::Spec { step, message } => {
                assert!(step == "usb" || step == "protocol.json", "{step}");
                message
            }
            e => panic!("{e}"),
        }
    }

    #[test]
    fn every_member_loads() {
        let p = crate::Protocol::from_value(&protocol(Some(usb()))).unwrap();
        let s = p.usb().unwrap();
        assert_eq!(s.device.vendor_id, 4660);
        assert_eq!(s.device.product_id, 22136);
        assert_eq!((s.interface, s.endpoint_out, s.endpoint_in), (1, 2, 129));
        assert_eq!((s.in_buffer_size, s.in_header_bytes), (64, 2));
        assert_eq!((s.send_timeout_ms, s.recv_timeout_ms), (500, 300));
        assert!(s.zero_length_packets && s.reset_on_start);
        assert_eq!(
            s.reenumeration,
            Some(Reenumeration {
                attempts: 3,
                interval_ms: 200
            })
        );
    }

    #[test]
    fn the_optional_members_default() {
        let mut u = usb();
        for k in [
            "zero_length_packets",
            "reset_on_start",
            "reenumeration",
            "in_header_bytes",
        ] {
            u.as_object_mut().unwrap().remove(k);
        }
        let p = crate::Protocol::from_value(&protocol(Some(u))).unwrap();
        let s = p.usb().unwrap();
        assert!(!s.zero_length_packets && !s.reset_on_start);
        assert_eq!(s.in_header_bytes, 0);
        assert_eq!(s.reenumeration, None);
    }

    #[test]
    fn a_protocol_without_usb_has_none() {
        assert!(crate::Protocol::from_value(&protocol(None))
            .unwrap()
            .usb()
            .is_none());
    }

    #[test]
    fn the_explicit_checks_name_usb_and_the_member() {
        let ok = UsbSettings::from_protocol(&json!({"usb": usb()}))
            .unwrap()
            .unwrap();
        let bad = |edit: &dyn Fn(&mut UsbSettings)| {
            let mut s = ok.clone();
            edit(&mut s);
            s.check().unwrap_err().to_string()
        };
        assert!(bad(&|s| s.endpoint_out = 0x82).contains("endpoint_out"));
        assert!(bad(&|s| s.endpoint_in = 0x01).contains("endpoint_in"));
        assert!(bad(&|s| s.endpoint_out = 0x00).contains("endpoint number"));
        assert!(bad(&|s| s.endpoint_in = 0x80).contains("endpoint number"));
        assert!(bad(&|s| s.in_buffer_size = 0).contains("in_buffer_size"));
        assert!(UsbSettings::from_protocol(&json!({})).unwrap().is_none());
        assert!(UsbSettings::from_protocol(&json!({"usb": {"interface": 1}})).is_err());
    }

    #[test]
    fn the_observed_endpoint_loads_and_defaults_to_none() {
        let mut u = usb();
        u["observed_endpoint_in"] = json!(131);
        let mut v = protocol(Some(u));
        v["schema_version"] = json!("0.3.7");
        let p = crate::Protocol::from_value(&v).unwrap();
        assert_eq!(p.usb().unwrap().observed_endpoint_in, Some(0x83));
        let p = crate::Protocol::from_value(&protocol(Some(usb()))).unwrap();
        assert_eq!(p.usb().unwrap().observed_endpoint_in, None);
    }

    #[test]
    fn the_observed_endpoint_refusals_name_the_member() {
        let with = |o: u64, version: &str| {
            let mut u = usb();
            u["observed_endpoint_in"] = json!(o);
            let mut v = protocol(Some(u));
            v["schema_version"] = json!(version);
            crate::Protocol::from_value(&v).unwrap_err().to_string()
        };
        let old = with(131, "0.3.6");
        assert!(
            old.contains("observed_endpoint_in") && old.contains("0.3.7"),
            "{old}"
        );
        assert!(with(3, "0.3.7").contains("observed_endpoint_in"));
        assert!(with(128, "0.3.7").contains("observed_endpoint_in"));
        assert!(with(129, "0.3.7").contains("observed_endpoint_in"));
    }

    #[test]
    fn the_four_refusals_are_spec_errors_naming_usb() {
        assert!(refused(|u| u["endpoint_out"] = json!(130)).contains("endpoint_out"));
        assert!(refused(|u| u["endpoint_in"] = json!(1)).contains("endpoint_in"));
        assert!(refused(|u| u["endpoint_out"] = json!(0)).contains("endpoint_out"));
        assert!(refused(|u| u["in_buffer_size"] = json!(0)).contains("in_buffer_size"));
    }

    fn layouts_value() -> Value {
        json!([{"product_id": 22137, "interface": 2, "endpoint_out": 4, "endpoint_in": 133,
                "observed_endpoint_in": 134, "evidence": "?", "source": ["capture"]}])
    }

    fn with_layouts(version: &str, edit: impl FnOnce(&mut Value)) -> Result<Option<UsbSettings>> {
        let mut u = usb();
        u["layouts"] = layouts_value();
        let mut v = protocol(Some(u));
        v["schema_version"] = json!(version);
        edit(&mut v["usb"]["layouts"]);
        UsbSettings::from_protocol(&v)
    }

    #[test]
    fn the_table_and_the_lookup() {
        let s = with_layouts("0.3.19", |_| {}).unwrap().unwrap();
        assert_eq!(s.product_ids(), vec![22136, 22137]);
        let top = s.layout(22136).unwrap();
        assert_eq!(
            (top.interface, top.endpoint_out, top.endpoint_in),
            (1, 2, 129)
        );
        let row = s.layout(22137).unwrap();
        assert_eq!(
            (row.interface, row.endpoint_out, row.endpoint_in),
            (2, 4, 133)
        );
        assert_eq!(row.observed_endpoint_in, Some(134));
        assert!(s.layout(1).is_none() && s.for_product(1).is_none());
        let r = s.for_product(22137).unwrap();
        assert_eq!(r.device.product_id, 22137);
        assert_eq!((r.interface, r.endpoint_out, r.endpoint_in), (2, 4, 133));
        assert_eq!((r.in_buffer_size, r.send_timeout_ms), (64, 500));
        assert_eq!(r.reenumeration, s.reenumeration);
        let plain = UsbSettings::from_protocol(&json!({"usb": usb()}))
            .unwrap()
            .unwrap();
        assert_eq!(plain.table().len(), 1);
    }

    #[test]
    fn a_row_without_an_observed_endpoint_observes_nothing() {
        let mut u = usb();
        u["observed_endpoint_in"] = json!(131);
        let mut l = layouts_value();
        l[0].as_object_mut().unwrap().remove("observed_endpoint_in");
        u["layouts"] = l;
        let s = UsbSettings::from_protocol(&json!({"usb": u}))
            .unwrap()
            .unwrap();
        assert_eq!(
            s.for_product(22136).unwrap().observed_endpoint_in,
            Some(131)
        );
        assert_eq!(s.for_product(22137).unwrap().observed_endpoint_in, None);
    }

    #[test]
    fn the_layouts_refusals_name_the_table_and_the_product_id() {
        let old = with_layouts("0.3.18", |_| {}).unwrap_err().to_string();
        assert!(old.contains("layouts") && old.contains("0.3.19"), "{old}");
        let bad = |edit: &dyn Fn(&mut Value)| {
            let e = with_layouts("0.3.19", |l| edit(&mut l[0]))
                .unwrap_err()
                .to_string();
            assert!(
                e.contains("usb.layouts") && (e.contains("22137") || e.contains("22136")),
                "{e}"
            );
            e
        };
        assert!(bad(&|r| r["endpoint_out"] = json!(130)).contains("endpoint_out"));
        assert!(bad(&|r| r["endpoint_out"] = json!(0)).contains("endpoint_out"));
        assert!(bad(&|r| r["endpoint_in"] = json!(2)).contains("endpoint_in"));
        assert!(bad(&|r| r["endpoint_in"] = json!(128)).contains("endpoint_in"));
        assert!(bad(&|r| r["observed_endpoint_in"] = json!(133)).contains("observed_endpoint_in"));
        assert!(bad(&|r| r["observed_endpoint_in"] = json!(3)).contains("observed_endpoint_in"));
        assert!(bad(&|r| r["product_id"] = json!(22136)).contains("22136"));
        let dup = with_layouts("0.3.19", |l| {
            let r = l[0].clone();
            l.as_array_mut().unwrap().push(r);
        })
        .unwrap_err()
        .to_string();
        assert!(dup.contains("22137") && dup.contains("layouts"), "{dup}");
    }
}
