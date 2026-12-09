//! The event subscription declaration (schema 0.3.32, capability P61, ADR 0040 WP-E1).
//!
//! A pack's protocol may declare, per declared event id, the step and frame layout that subscribe to the event and
//! those that cancel the subscription.
//!
//! * This is a declaration and its loader checks only. No machine, driver, report or binding reads it. The loader keeps
//!   every subscribe and cancel layout out of every `read_allowlist` and `write_set` rule and apart from the unlock and
//!   re-lock layouts, so the unchanged gate refuses these frames by default. A later package (WP-E2) adds a read-only
//!   opt-in and must relax the rule that keeps the layouts out of the read rules.
//! * This module is sans-IO.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced `subscriptions`.
const SINCE: (u64, u64, u64) = (0, 3, 32);

fn err(event: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("subscriptions {event}"),
        message,
    }
}

/// A step and the frame layout it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionFrame {
    /// The protocol step.
    pub step: String,
    /// The frame layout.
    pub layout: String,
}

/// One subscription declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    /// The id of the declared event.
    pub event: String,
    /// The frame that subscribes to the event.
    pub subscribe: SubscriptionFrame,
    /// The frame that cancels the subscription.
    pub cancel: SubscriptionFrame,
    /// The one-line explanation of the entry.
    pub doc: String,
}

/// The subscription declarations of a whole protocol.
#[derive(Debug, Clone, Default)]
pub struct SubscriptionSet {
    items: Vec<Subscription>,
}

impl SubscriptionSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The entries in declaration order.
    pub fn entries(&self) -> &[Subscription] {
        &self.items
    }

    /// The entry of an event id.
    pub fn for_event(&self, event: &str) -> Option<&Subscription> {
        self.items.iter().find(|s| s.event == event)
    }
}

#[derive(Deserialize, Clone)]
struct FrameDecl {
    step: String,
    layout: String,
}

#[derive(Deserialize)]
struct Decl {
    event: String,
    subscribe: FrameDecl,
    cancel: FrameDecl,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize)]
struct EventId {
    id: String,
}

#[derive(Deserialize)]
struct UnlockLayouts {
    unlock: FrameDecl,
    #[serde(default)]
    relock: Option<FrameDecl>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    subscriptions: Vec<Decl>,
    #[serde(default)]
    events: Vec<EventId>,
    #[serde(default)]
    steps: Vec<Named>,
    #[serde(default)]
    frame_layouts: Vec<Named>,
    #[serde(default)]
    unlock: Vec<UnlockLayouts>,
}

/// The subscription declarations of a `protocol.json` value (schema 0.3.32). A dictionary without the section yields an
/// empty set. Every refusal names the event id and the reason.
pub(crate) fn load(v: &Value) -> Result<SubscriptionSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| err("-", e.to_string()))?;
    if f.subscriptions.is_empty() {
        return Ok(SubscriptionSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(ProtoError::Spec {
            step: "subscriptions".to_string(),
            message: "the section subscriptions needs a schema_version of 0.3.32 or above"
                .to_string(),
        });
    }
    let events: BTreeSet<&String> = f.events.iter().map(|e| &e.id).collect();
    let steps: BTreeSet<&String> = f.steps.iter().map(|s| &s.key).collect();
    let layouts: BTreeSet<&String> = f.frame_layouts.iter().map(|l| &l.key).collect();
    let credential: BTreeSet<&String> = f
        .unlock
        .iter()
        .flat_map(|u| std::iter::once(&u.unlock.layout).chain(u.relock.iter().map(|r| &r.layout)))
        .collect();

    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    for d in &f.subscriptions {
        let bad = |m: String| err(&d.event, m);
        if !events.contains(&d.event) {
            return Err(bad("the event is not a declared event".to_string()));
        }
        if !seen.insert(d.event.clone()) {
            return Err(bad("the event has a second subscription entry".to_string()));
        }
        for (what, frame) in [("subscribe", &d.subscribe), ("cancel", &d.cancel)] {
            if !steps.contains(&frame.step) {
                return Err(bad(format!(
                    "the {what} step {:?} is not a step of the protocol",
                    frame.step
                )));
            }
            if !layouts.contains(&frame.layout) {
                return Err(bad(format!(
                    "the {what} layout {:?} is not a frame layout",
                    frame.layout
                )));
            }
            if credential.contains(&frame.layout) {
                return Err(bad(format!(
                    "the {what} layout {:?} is also an unlock or re-lock layout",
                    frame.layout
                )));
            }
        }
        if d.subscribe.layout == d.cancel.layout {
            return Err(bad(format!(
                "the subscribe and cancel layouts are both {:?}",
                d.subscribe.layout
            )));
        }
        items.push(Subscription {
            event: d.event.clone(),
            subscribe: SubscriptionFrame {
                step: d.subscribe.step.clone(),
                layout: d.subscribe.layout.clone(),
            },
            cancel: SubscriptionFrame {
                step: d.cancel.step.clone(),
                layout: d.cancel.layout.clone(),
            },
            doc: d.doc.clone(),
        });
    }

    // No ordinary rule admits a subscribe or cancel frame in this version.
    for section in ["read_allowlist", "write_set"] {
        for r in v[section].as_array().into_iter().flatten() {
            let Some(layout) = r["match"]["layout"].as_str() else {
                continue;
            };
            let hit = items
                .iter()
                .find(|s| s.subscribe.layout == layout || s.cancel.layout == layout);
            if let Some(s) = hit {
                return Err(ProtoError::Rules {
                    id: r["id"].as_str().unwrap_or("-").to_string(),
                    message: format!(
                        "the entry in {section} matches the layout {layout}, which the subscription of the event {:?} uses: no ordinary rule may admit it in this version",
                        s.event
                    ),
                });
            }
        }
    }
    Ok(SubscriptionSet { items })
}
