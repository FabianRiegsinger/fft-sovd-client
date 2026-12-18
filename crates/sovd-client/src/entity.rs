//! Addressing SOVD entities.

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
