//! Integration tests against a running Eclipse OpenSOVD gateway with mock
//! entities. Start one, then run with the server root in `SOVD_TEST_ROOT`:
//!
//! ```sh
//! docker build -t fft-sovd-client/opensovd-gateway docker/opensovd-gateway
//! docker run --rm -d -p 7690:7690 fft-sovd-client/opensovd-gateway
//! SOVD_TEST_ROOT=http://127.0.0.1:7690/sovd cargo test -p sovd-client --test opensovd_gateway
//! ```
//!
//! Without `SOVD_TEST_ROOT` every test returns early and passes, so a plain
//! `cargo test` stays offline. The expected ids come from OpenSOVD's mock
//! topology (opensovd-mocks) at the commit pinned in the Dockerfile.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::Duration;

use sovd_client::models::DataCategory;
use sovd_client::{DataQuery, EntityRef, FaultQuery, SovdClient};

async fn client() -> Option<SovdClient> {
    let root = std::env::var("SOVD_TEST_ROOT").ok()?;
    let builder = SovdClient::builder().timeout(Duration::from_secs(5));
    Some(
        SovdClient::discover(&root, builder)
            .await
            .expect("discover"),
    )
}

fn ids<T>(items: &[T], id: impl Fn(&T) -> &str) -> Vec<String> {
    items.iter().map(|i| id(i).to_owned()).collect()
}

#[tokio::test]
async fn discovers_v1_through_version_info() {
    let Some(c) = client().await else { return };
    assert!(
        c.base_url().path().ends_with("/sovd/v1/"),
        "{}",
        c.base_url()
    );
    let info = c.version_info().await.expect("version_info");
    let v = &info.sovd_info[0];
    assert_eq!(v.version, "1.1.0");
    let vendor = v.vendor_info.as_ref().expect("vendor_info");
    assert_eq!(vendor.name.as_deref(), Some("OpenSOVD"));
}

#[tokio::test]
async fn server_capabilities_link_entity_collections() {
    let Some(c) = client().await else { return };
    let caps = c.server_capabilities().await.expect("caps");
    assert!(caps.id.is_empty());
    assert!(caps.components.is_some());
    assert!(caps.apps.is_some());
    assert!(caps.areas.is_some());
}

#[tokio::test]
async fn lists_components_apps_and_areas() {
    let Some(c) = client().await else { return };
    let components = c.list_components().await.expect("components");
    assert_eq!(ids(&components, |e| &e.id), ["ecu", "gateway"]);
    assert_eq!(components[0].name, "Engine Control Unit");

    let apps = c.list_apps().await.expect("apps");
    assert!(ids(&apps, |e| &e.id).contains(&"engine_control".to_owned()));

    let areas = c.list_areas().await.expect("areas");
    assert_eq!(ids(&areas, |e| &e.id), ["powertrain", "network"]);

    let tagged = c
        .list_components_tagged(&["network"])
        .await
        .expect("tagged");
    assert_eq!(ids(&tagged, |e| &e.id), ["gateway"]);
}

#[tokio::test]
async fn reads_entity_capabilities_and_relations() {
    let Some(c) = client().await else { return };
    let ecu = EntityRef::component("ecu");
    let caps = c.entity(&ecu).await.expect("ecu");
    assert_eq!(caps.name, "Engine Control Unit");
    assert!(caps.data.is_some());
    assert!(caps.faults.is_some());
    assert!(caps.belongs_to.is_some());

    let hosts = c.hosts(&ecu).await.expect("hosts");
    assert_eq!(ids(&hosts, |e| &e.id), ["engine_control"]);

    let contains = c
        .contains(&EntityRef::area("powertrain"))
        .await
        .expect("contains");
    assert!(ids(&contains, |e| &e.id).contains(&"ecu".to_owned()));
}

#[tokio::test]
async fn unknown_entity_is_a_typed_404() {
    let Some(c) = client().await else { return };
    let err = c.entity(&EntityRef::component("nope")).await.unwrap_err();
    assert!(err.is_not_found(), "{err}");
    let body = err.sovd_error().expect("GenericError body");
    assert_eq!(
        body.error_code,
        sovd_client::models::ErrorCode::VendorSpecific
    );
    assert_eq!(body.vendor_code.as_deref(), Some("entity-not-found"));
}

#[tokio::test]
async fn lists_and_filters_data() {
    let Some(c) = client().await else { return };
    let ecu = EntityRef::component("ecu");
    let all = c
        .list_data(&ecu, &DataQuery::default())
        .await
        .expect("data");
    assert!(ids(&all, |d| &d.id).contains(&"voltage".to_owned()));

    let ident = c
        .list_data(
            &ecu,
            &DataQuery::default().category(DataCategory::IdentData),
        )
        .await
        .expect("identData");
    assert!(!ident.is_empty());
    assert!(ident.iter().all(|d| d.category == DataCategory::IdentData));

    let cats = c.data_categories(&ecu).await.expect("categories");
    assert!(cats.iter().any(|c| c.item == DataCategory::CurrentData));

    let groups = c
        .data_groups(&ecu, Some(&DataCategory::CurrentData))
        .await
        .expect("groups");
    assert!(ids(&groups, |g| &g.id).contains(&"power".to_owned()));
}

#[tokio::test]
async fn reads_data_values() {
    let Some(c) = client().await else { return };
    let ecu = EntityRef::component("ecu");
    let v = c.read_data(&ecu, "voltage").await.expect("voltage");
    assert_eq!(v.id, "voltage");
    assert!(!v.data.is_null());

    // Ids with dots must survive path encoding.
    let sw = c.read_data(&ecu, "sw.version").await.expect("sw.version");
    assert_eq!(sw.id, "sw.version");

    let with_schema = c
        .read_data_with_schema(&ecu, "voltage")
        .await
        .expect("schema");
    assert!(with_schema.schema.is_some());

    let err = c.read_data(&ecu, "does-not-exist").await.unwrap_err();
    assert!(err.is_not_found(), "{err}");
}

#[tokio::test]
async fn lists_filters_and_reads_faults() {
    let Some(c) = client().await else { return };
    let ecu = EntityRef::component("ecu");
    let faults = c
        .list_faults(&ecu, &FaultQuery::default())
        .await
        .expect("faults");
    assert_eq!(
        ids(&faults, |f| &f.code),
        ["fuelPressureLow", "coolantSensorSignalLost"]
    );
    assert_eq!(faults[0].severity, Some(2));

    let severe = c
        .list_faults(&ecu, &FaultQuery::default().severity(2))
        .await
        .expect("severity filter");
    assert_eq!(ids(&severe, |f| &f.code), ["fuelPressureLow"]);

    let tagged = c
        .list_faults(&ecu, &FaultQuery::default().tag("emissions"))
        .await
        .expect("tag filter");
    assert_eq!(ids(&tagged, |f| &f.code), ["coolantSensorSignalLost"]);

    let detail = c.get_fault(&ecu, "fuelPressureLow").await.expect("detail");
    assert_eq!(detail.item.code, "fuelPressureLow");

    let err = c.get_fault(&ecu, "P9999").await.unwrap_err();
    assert!(err.is_not_found(), "{err}");
}

#[tokio::test]
async fn entity_without_faults_answers_resource_not_found() {
    let Some(c) = client().await else { return };
    let err = c
        .list_faults(&EntityRef::component("gateway"), &FaultQuery::default())
        .await
        .unwrap_err();
    let body = err.sovd_error().expect("body");
    assert_eq!(body.vendor_code.as_deref(), Some("resource-not-found"));
}
