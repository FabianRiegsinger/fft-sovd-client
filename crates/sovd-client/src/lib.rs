//! Typed async client for the SOVD (ISO 17978-3) REST API, covering the read
//! paths (version discovery, entities, data, faults) and software updates
//! ([`updates`], with the end-to-end flow in [`flash`]).
//!
//! Wire types follow Eclipse OpenSOVD (`opensovd-models`), and the client is
//! tested against the OpenSOVD gateway.
//!
//! ```no_run
//! use sovd_client::{EntityRef, FaultQuery, SovdClient};
//!
//! # async fn run() -> sovd_client::Result<()> {
//! let client = SovdClient::discover("http://localhost:7690/sovd", SovdClient::builder()).await?;
//! for c in client.list_components().await? {
//!     let ecu = EntityRef::component(&c.id);
//!     let faults = client.list_faults(&ecu, &FaultQuery::default()).await?;
//!     println!("{}: {} faults", c.name, faults.len());
//! }
//! # Ok(())
//! # }
//! ```

pub mod bulk_data;
mod client;
mod entity;
mod error;
pub mod flash;
pub mod intel_hex;
pub mod models;
pub mod operations;
mod query;
pub mod tls;
pub mod updates;

pub use client::{SovdClient, SovdClientBuilder};
pub use entity::{EntityKind, EntityRef};
pub use error::{Error, Result};
pub use models::{
    DataCategory, DataMetadata, DataValue, EntityCapabilities, EntityReference, Fault, FaultDetail,
    GenericError, SovdInfo, VersionInfo,
};
pub use query::{DataQuery, FaultQuery};
