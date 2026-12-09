//! Unit tier of rigpack-proto: framers, plan, both machines and the failure reasons, the gate and the write policy, with the in-crate demo
//! protocol (`testkit`).

mod bit_fields;
mod ble_settings;
mod clone;
mod compat;
mod credential;
mod device_info;
mod diagnostic_read;
mod events;
mod explain;
mod file_session;
mod fixed_padded;
mod framer;
mod gate;
mod generation;
mod growing_read;
mod link;
mod live;
mod mirror;
mod model_access;
mod operator_value;
mod padded_gate;
mod plan;
mod prepared_read;
mod preserve;
mod purge;
mod radio_clone;
mod readback;
mod readback_scope;
mod record_read;
mod subscriptions;
mod timing;
mod unlock;
mod variant;
mod write_policy;
