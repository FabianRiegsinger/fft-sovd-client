//! Query filters for list calls.

use crate::models::DataCategory;

/// Filters for `GET .../data`. Empty means no filter.
#[derive(Debug, Clone, Default)]
pub struct DataQuery {
    pub categories: Vec<DataCategory>,
    pub groups: Vec<String>,
    pub tags: Vec<String>,
}

impl DataQuery {
    #[must_use]
    pub fn category(mut self, c: DataCategory) -> Self {
        self.categories.push(c);
        self
    }

    #[must_use]
    pub fn group(mut self, g: impl Into<String>) -> Self {
        self.groups.push(g.into());
        self
    }

    #[must_use]
    pub fn tag(mut self, t: impl Into<String>) -> Self {
        self.tags.push(t.into());
        self
    }

    /// Repeated keys, as OpenSOVD parses them (`categories=a&categories=b`).
    pub(crate) fn pairs(&self) -> Vec<(&str, &str)> {
        let mut q: Vec<(&str, &str)> = Vec::new();
        q.extend(self.categories.iter().map(|c| ("categories", c.as_str())));
        q.extend(self.groups.iter().map(|g| ("groups", g.as_str())));
        q.extend(self.tags.iter().map(|t| ("tags", t.as_str())));
        q
    }
}

/// Filters for `GET .../faults`. Empty means no filter.
#[derive(Debug, Clone, Default)]
pub struct FaultQuery {
    /// Faults at this severity or more severe (lower number).
    pub severity: Option<u32>,
    pub scope: Option<String>,
    pub tags: Vec<String>,
    /// Status filters, sent as `status[key]=value`, e.g. `("state", "active")`.
    pub status: Vec<(String, String)>,
}

impl FaultQuery {
    #[must_use]
    pub fn severity(mut self, s: u32) -> Self {
        self.severity = Some(s);
        self
    }

    #[must_use]
    pub fn scope(mut self, s: impl Into<String>) -> Self {
        self.scope = Some(s.into());
        self
    }

    #[must_use]
    pub fn tag(mut self, t: impl Into<String>) -> Self {
        self.tags.push(t.into());
        self
    }

    #[must_use]
    pub fn status(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.status.push((key.into(), value.into()));
        self
    }

    pub(crate) fn pairs(&self) -> Vec<(String, String)> {
        let mut q = Vec::new();
        if let Some(s) = self.severity {
            q.push(("severity".to_owned(), s.to_string()));
        }
        if let Some(s) = &self.scope {
            q.push(("scope".to_owned(), s.clone()));
        }
        q.extend(self.tags.iter().map(|t| ("tags".to_owned(), t.clone())));
        q.extend(
            self.status
                .iter()
                .map(|(k, v)| (format!("status[{k}]"), v.clone())),
        );
        q
    }
}
