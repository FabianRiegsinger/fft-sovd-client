//! Addressing SOVD entities.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The kind of a top-level SOVD entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntityKind {
    Component,
    App,
    Area,
    Function,
}

impl EntityKind {
    /// The collection path segment, e.g. `components`.
    #[must_use]
    pub fn collection(self) -> &'static str {
        match self {
            Self::Component => "components",
            Self::App => "apps",
            Self::Area => "areas",
            Self::Function => "functions",
        }
    }
}

/// Points at one entity, so data and fault calls work on any entity kind.
///
/// Sub-entities nest: `EntityRef::component("hpc").child("ecu1")` addresses
/// `/components/hpc/subcomponents/ecu1`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EntityRef {
    pub kind: EntityKind,
    pub id: String,
    /// Path of sub-entity ids below `id` (subcomponents or subareas).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub: Vec<String>,
}

impl EntityRef {
    #[must_use]
    pub fn new(kind: EntityKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
            sub: Vec::new(),
        }
    }

    #[must_use]
    pub fn component(id: impl Into<String>) -> Self {
        Self::new(EntityKind::Component, id)
    }

    #[must_use]
    pub fn app(id: impl Into<String>) -> Self {
        Self::new(EntityKind::App, id)
    }

    #[must_use]
    pub fn area(id: impl Into<String>) -> Self {
        Self::new(EntityKind::Area, id)
    }

    /// A subcomponent (for components) or subarea (for areas) of this entity.
    #[must_use]
    pub fn child(mut self, id: impl Into<String>) -> Self {
        self.sub.push(id.into());
        self
    }

    /// Unencoded path segments below the base URI.
    #[must_use]
    pub fn segments(&self) -> Vec<&str> {
        let child = match self.kind {
            EntityKind::Area => "subareas",
            _ => "subcomponents",
        };
        let mut segs = vec![self.kind.collection(), self.id.as_str()];
        for id in &self.sub {
            segs.push(child);
            segs.push(id);
        }
        segs
    }
}

/// [`EntityRef::segments`] as one path, e.g. `components/hpc/subcomponents/ecu1`.
impl fmt::Display for EntityRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.segments().join("/"))
    }
}

/// `kind/id[/sub...]` as people type it (`apps/x`, `c/hpc/ecu1`), or the path
/// [`EntityRef`] displays as.
impl FromStr for EntityRef {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s
            .split('/')
            .filter(|p| !matches!(*p, "" | "subcomponents" | "subareas"));
        let (Some(kind), Some(id)) = (parts.next(), parts.next()) else {
            return Err(format!("expected kind/id, e.g. components/hpc, got {s:?}"));
        };
        let kind = match kind.to_ascii_lowercase().as_str() {
            "component" | "components" | "c" => EntityKind::Component,
            "app" | "apps" | "a" => EntityKind::App,
            "area" | "areas" => EntityKind::Area,
            "function" | "functions" | "f" => EntityKind::Function,
            other => {
                return Err(format!(
                    "unknown entity kind {other:?} (use components, apps, areas or functions)"
                ))
            }
        };
        Ok(parts.fold(Self::new(kind, id), Self::child))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn parses_what_it_displays() {
        let e = EntityRef::component("hpc").child("ecu1");
        assert_eq!(e.to_string(), "components/hpc/subcomponents/ecu1");
        assert_eq!(e.to_string().parse::<EntityRef>().unwrap(), e);
        assert_eq!("c/hpc/ecu1".parse::<EntityRef>().unwrap(), e);
    }
}
