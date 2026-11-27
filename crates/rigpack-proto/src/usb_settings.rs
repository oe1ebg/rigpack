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
}

/// The schema version that introduced `observed_endpoint_in`.
const OBSERVED_SINCE: (u64, u64, u64) = (0, 3, 7);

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
        s.check()?;
        Ok(Some(s))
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
}
