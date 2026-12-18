//! Wire types for the SOVD read paths (ISO 17978-3).
//!
//! Field names and shapes mirror `opensovd-models` from
//! eclipse-opensovd/opensovd-core, so responses from the OpenSOVD gateway
//! deserialize one to one. Every type is `Serialize + Deserialize + Clone`
//! so it can pass through Tauri commands unchanged. Unknown fields are
//! ignored, so newer servers that add fields keep working.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A list response: `{ "items": [...] }`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection<T> {
    pub items: Vec<T>,
    /// Response schema, only sent for `include-schema=true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
}

// ---------------------------------------------------------------- version-info

/// `GET {root}/version-info`: the SOVD versions a server offers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionInfo {
    pub sovd_info: Vec<SovdInfo>,
}

/// One SOVD API version and where it is mounted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SovdInfo {
    /// SOVD standard version, e.g. `1.1.0`.
    pub version: String,
    /// Absolute base URI of that version, e.g. `http://host:7690/sovd/v1`.
    pub base_uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_info: Option<VendorInfo>,
}

/// Vendor info as OpenSOVD sends it. Other servers may send other fields;
/// those land in `extra`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorInfo {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// ------------------------------------------------------------------- discovery

/// One entry of an entity list (`/components`, `/apps`, `/areas`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityReference {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_id: Option<String>,
    /// Absolute URI of the entity.
    pub href: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// Capabilities of the server root or one entity: which resource
/// collections it offers. A `None` link means the collection is not offered.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityCapabilities {
    /// Empty for the server root.
    #[serde(default)]
    pub id: String,
    /// Empty for the server root.
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_id: Option<String>,
    /// Variant identification, a value per key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<Map<String, Value>>,

    // Resource collections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configurations: Option<String>,
    #[serde(default, rename = "bulk-data", skip_serializing_if = "Option::is_none")]
    pub bulk_data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(
        default,
        rename = "data-lists",
        skip_serializing_if = "Option::is_none"
    )]
    pub data_lists: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faults: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operations: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs: Option<String>,

    // Root-level entity collections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apps: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub functions: Option<String>,

    // Relations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcomponents: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subareas: Option<String>,
    #[serde(
        default,
        rename = "belongs-to",
        skip_serializing_if = "Option::is_none"
    )]
    pub belongs_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts: Option<String>,
    #[serde(
        default,
        rename = "is-located-on",
        skip_serializing_if = "Option::is_none"
    )]
    pub located_on: Option<String>,
    #[serde(
        default,
        rename = "depends-on",
        skip_serializing_if = "Option::is_none"
    )]
    pub depends_on: Option<String>,
}

// ------------------------------------------------------------------------ data

/// SOVD data category. Custom categories use an `x-<ext>-` prefix.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataCategory {
    /// Identifications: fixed values such as part number or VIN.
    IdentData,
    /// Measurements: values that change, such as battery voltage.
    CurrentData,
    /// Parameters: read/write values.
    StoredData,
    /// System information, such as CPU load.
    SysInfo,
    #[serde(untagged)]
    Custom(String),
}

impl DataCategory {
    /// The wire name, as used in query strings.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::IdentData => "identData",
            Self::CurrentData => "currentData",
            Self::StoredData => "storedData",
            Self::SysInfo => "sysInfo",
            Self::Custom(s) => s,
        }
    }
}

/// One entry of `GET .../data`: what a data resource is, not its value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataMetadata {
    pub id: String,
    pub name: String,
    pub category: DataCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// `GET .../data/{id}`: the value of one data resource.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataValue {
    pub id: String,
    /// The value; its shape is defined per resource (see `schema`).
    pub data: Value,
    /// Set when (parts of) the value could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<DataError>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
}

/// One entry of `GET .../data-categories`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataCategoryInfo {
    pub item: DataCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_translation_id: Option<String>,
}

/// One entry of `GET .../data-groups`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataGroup {
    pub id: String,
    pub category: DataCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_translation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_translation_id: Option<String>,
}

// ---------------------------------------------------------------------- faults

/// A fault (DTC) reported by an entity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fault {
    /// Fault code in the entity's native form, e.g. a UDS DTC.
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_code: Option<String>,
    pub fault_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault_translation_id: Option<String>,
    /// Lower number means more severe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<u32>,
    /// OEM-specific status attributes (e.g. UDS status bits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symptom: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symptom_translation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// `GET .../faults/{code}`: one fault plus its environment data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaultDetail {
    pub item: Fault,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_data: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<DataError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
}

// ---------------------------------------------------------------------- errors

/// SOVD error codes. Codes this crate does not know yet land in `Other`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    ErrorResponse,
    IncompleteRequest,
    InsufficientAccessRights,
    InvalidResponseContent,
    InvalidSignature,
    LockBroken,
    NotResponding,
    PreconditionNotFulfilled,
    SovdServerFailure,
    SovdServerMisconfigured,
    UpdateAutomatedNotSupported,
    UpdateExecutionInProgress,
    UpdatePreparationInProgress,
    UpdateProcessInProgress,
    /// Details are in `vendor_code`. OpenSOVD uses this for 404s, with
    /// `vendor_code` `resource-not-found` or `entity-not-found`.
    VendorSpecific,
    #[serde(untagged)]
    Other(String),
}

/// The SOVD `GenericError` body sent with 4xx/5xx responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenericError {
    pub error_code: ErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_code: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<HashMap<String, Value>>,
}

/// An error about one element of a value, addressed by JSON pointer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataError {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<GenericError>,
}
