//! What changed between two snapshots ([`crate::snapshot`]) of an entity:
//! software version, data values, faults and offered collections. Used by
//! `fft-sovd diff` and the app's Compare button, typically to check an ECU
//! before and after flashing.
//!
//! Works on the JSON documents, so snapshots written by older versions or by
//! either tool compare fine.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

impl Change {
    /// `+`, `-` or `~`, for text output.
    #[must_use]
    pub fn sign(self) -> char {
        match self {
            Self::Added => '+',
            Self::Removed => '-',
            Self::Changed => '~',
        }
    }
}

/// One difference: a data value, a fault or an offered collection.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Data id, fault code or collection name.
    pub id: String,
    /// Human name where the snapshot has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub change: Change,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDiff {
    /// Entity of each side (they may differ when comparing two ECUs).
    pub entity: (String, String),
    /// `takenAt` of each side.
    pub taken_at: (String, String),
    /// `Some` if the software version changed.
    pub sw_version: Option<(Option<String>, Option<String>)>,
    pub data: Vec<Item>,
    pub faults: Vec<Item>,
    /// Collections offered by one side only.
    pub offers: Vec<Item>,
}

impl SnapshotDiff {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sw_version.is_none()
            && self.data.is_empty()
            && self.faults.is_empty()
            && self.offers.is_empty()
    }

    /// Number of differences.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.sw_version.is_some())
            .saturating_add(self.data.len())
            .saturating_add(self.faults.len())
            .saturating_add(self.offers.len())
    }
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// What a data entry holds for comparing: its value, else its error.
fn data_state(e: &Value) -> Value {
    match (e.get("value"), e.get("error")) {
        (Some(v), _) if !v.is_null() => v.clone(),
        (_, Some(err)) if !err.is_null() => serde_json::json!({ "error": err }),
        _ => Value::Null,
    }
}

/// Entries of `list` keyed by `key`, with `name` and the compared state.
fn keyed(
    list: Option<&Value>,
    key: &str,
    state: fn(&Value) -> Value,
) -> BTreeMap<String, (Option<String>, Value)> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let id = e.get(key)?.as_str()?.to_owned();
            let name = e
                .get("name")
                .or_else(|| e.get("fault_name"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some((id, (name, state(e))))
        })
        .collect()
}

fn compare(
    a: &BTreeMap<String, (Option<String>, Value)>,
    b: &BTreeMap<String, (Option<String>, Value)>,
) -> Vec<Item> {
    let mut out = Vec::new();
    for (id, (name, va)) in a {
        match b.get(id) {
            None => out.push(Item {
                id: id.clone(),
                name: name.clone(),
                change: Change::Removed,
                before: Some(va.clone()),
                after: None,
            }),
            Some((nb, vb)) if vb != va => out.push(Item {
                id: id.clone(),
                name: nb.clone().or_else(|| name.clone()),
                change: Change::Changed,
                before: Some(va.clone()),
                after: Some(vb.clone()),
            }),
            Some(_) => {}
        }
    }
    for (id, (name, vb)) in b {
        if !a.contains_key(id) {
            out.push(Item {
                id: id.clone(),
                name: name.clone(),
                change: Change::Added,
                before: None,
                after: Some(vb.clone()),
            });
        }
    }
    out
}

/// A fault compared by its whole entry minus volatile fields.
fn fault_state(f: &Value) -> Value {
    let mut f = f.clone();
    if let Some(o) = f.as_object_mut() {
        o.remove("code");
        o.remove("href");
    }
    f
}

/// Collection names a snapshot's capabilities offer.
fn offers(s: &Value) -> BTreeMap<String, (Option<String>, Value)> {
    s.get("capabilities")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(k, v)| v.is_string() && !matches!(k.as_str(), "id" | "name" | "translation_id"))
        .map(|(k, v)| (k.replace('_', "-"), (None, v.clone())))
        .collect()
}

/// Compares two snapshot documents.
#[must_use]
pub fn diff(before: &Value, after: &Value) -> SnapshotDiff {
    let sw = |s: &Value| {
        s.get("swVersion")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let (sa, sb) = (sw(before), sw(after));
    let mut offered = compare(&offers(before), &offers(after));
    // A URL that moved is not interesting; only presence is.
    offered.retain(|i| i.change != Change::Changed);
    SnapshotDiff {
        entity: (text(before, "entity"), text(after, "entity")),
        taken_at: (text(before, "takenAt"), text(after, "takenAt")),
        sw_version: (sa != sb).then_some((sa, sb)),
        data: compare(
            &keyed(before.get("data"), "id", data_state),
            &keyed(after.get("data"), "id", data_state),
        ),
        faults: compare(
            &keyed(before.get("faults"), "code", fault_state),
            &keyed(after.get("faults"), "code", fault_state),
        ),
        offers: offered,
    }
}

/// A value as one short line: strings bare, `{"value": x}` as x.
#[must_use]
pub fn short(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "–".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) if o.len() == 1 => short(o.values().next()),
        Some(v) => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snap(sw: &str, speed: i64, faults: &Value) -> Value {
        json!({
            "takenAt": "2026-12-19T08:00:00.000Z",
            "entity": "components/bcm",
            "capabilities": { "id": "bcm", "data": "/d", "faults": "/f" },
            "swVersion": sw,
            "data": [
                { "id": "sw.version", "name": "Software version", "category": "identData", "value": { "value": sw } },
                { "id": "speed", "name": "Speed", "category": "currentData", "value": speed },
                { "id": "vin", "name": "VIN", "category": "identData", "error": "404" }
            ],
            "faults": faults
        })
    }

    #[test]
    fn same_snapshot_has_no_differences() {
        let a = snap("1.0", 3, &json!([]));
        let d = diff(&a, &a);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(d.len(), 0);
    }

    #[test]
    fn finds_version_data_and_fault_changes() {
        let a = snap(
            "1.0",
            3,
            &json!([
                { "code": "P1", "fault_name": "Door", "severity": 2, "status": { "active": "1" } },
                { "code": "P2", "fault_name": "Light", "severity": 1 }
            ]),
        );
        let mut b = snap(
            "1.1",
            3,
            &json!([
                { "code": "P1", "fault_name": "Door", "severity": 2, "status": { "active": "0" } },
                { "code": "P3", "fault_name": "Seat", "severity": 1 }
            ]),
        );
        b["capabilities"]["operations"] = json!("/o");
        let d = diff(&a, &b);
        assert_eq!(d.sw_version, Some((Some("1.0".into()), Some("1.1".into()))));
        assert_eq!(d.data.len(), 1);
        assert_eq!(d.data[0].id, "sw.version");
        assert_eq!(short(d.data[0].after.as_ref()), "1.1");
        let faults: Vec<(&str, Change)> =
            d.faults.iter().map(|i| (i.id.as_str(), i.change)).collect();
        assert_eq!(
            faults,
            [
                ("P1", Change::Changed),
                ("P2", Change::Removed),
                ("P3", Change::Added)
            ]
        );
        assert_eq!(d.faults[2].name.as_deref(), Some("Seat"));
        assert_eq!(d.offers.len(), 1);
        assert_eq!(d.offers[0].id, "operations");
        assert_eq!(d.offers[0].change, Change::Added);
        assert_eq!(d.len(), 6);
    }
}
