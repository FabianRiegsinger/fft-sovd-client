//! Offline tests of request shaping and error mapping, against a stub server.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::time::Duration;

use sovd_client::{EntityRef, Error, FaultQuery, SovdClient};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn empty() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({ "items": [] }))
}

#[tokio::test]
async fn sends_bearer_token_and_accept_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components"))
        .and(header("authorization", "Bearer s3cret"))
        .and(header("accept", "application/json"))
        .respond_with(empty())
        .expect(1)
        .mount(&server)
        .await;
    let c = SovdClient::builder()
        .base_url(format!("{}/sovd/v1", server.uri()))
        .bearer_token("s3cret")
        .build()
        .unwrap();
    assert_eq!(c.list_components().await.unwrap(), Vec::new());
}

#[tokio::test]
async fn percent_encodes_ids_as_single_segments() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/a%2Fb/faults"))
        .respond_with(empty())
        .expect(1)
        .mount(&server)
        .await;
    let c = SovdClient::new(&format!("{}/sovd/v1/", server.uri())).unwrap();
    c.list_faults(&EntityRef::component("a/b"), &FaultQuery::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn nested_subcomponents_build_the_right_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/components/hpc/subcomponents/ecu1/data"))
        .respond_with(empty())
        .expect(1)
        .mount(&server)
        .await;
    let c = SovdClient::new(&format!("{}/v1", server.uri())).unwrap();
    c.list_data(
        &EntityRef::component("hpc").child("ecu1"),
        &sovd_client::DataQuery::default(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn fault_filters_use_opensovd_query_shape() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/components/ecu/faults"))
        .and(query_param("severity", "3"))
        .and(query_param("scope", "engine"))
        .and(query_param("status[state]", "active"))
        .respond_with(empty())
        .expect(1)
        .mount(&server)
        .await;
    let c = SovdClient::new(&format!("{}/v1", server.uri())).unwrap();
    let q = FaultQuery::default()
        .severity(3)
        .scope("engine")
        .status("state", "active");
    c.list_faults(&EntityRef::component("ecu"), &q)
        .await
        .unwrap();
}

#[tokio::test]
async fn non_json_error_body_is_kept_raw() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(502).set_body_string("bad gateway"))
        .mount(&server)
        .await;
    let c = SovdClient::new(&format!("{}/v1", server.uri())).unwrap();
    match c.list_components().await.unwrap_err() {
        Error::Status { status, body, raw } => {
            assert_eq!(status.as_u16(), 502);
            assert!(body.is_none());
            assert_eq!(raw.as_deref(), Some("bad gateway"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn unexpected_shape_is_a_decode_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"nope": 1})))
        .mount(&server)
        .await;
    let c = SovdClient::new(&format!("{}/v1", server.uri())).unwrap();
    assert!(matches!(
        c.list_components().await.unwrap_err(),
        Error::Decode { .. }
    ));
}

#[tokio::test]
async fn slow_server_maps_to_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(empty().set_delay(Duration::from_millis(500)))
        .mount(&server)
        .await;
    let c = SovdClient::builder()
        .base_url(format!("{}/v1", server.uri()))
        .timeout(Duration::from_millis(50))
        .build()
        .unwrap();
    assert!(matches!(
        c.list_components().await.unwrap_err(),
        Error::Timeout(_)
    ));
}

#[tokio::test]
async fn discover_picks_a_matching_version() {
    let server = MockServer::start().await;
    let uri = server.uri();
    Mock::given(method("GET"))
        .and(path("/sovd/version-info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "sovd_info": [
                { "version": "1.0.0", "base_uri": format!("{uri}/sovd/v0") },
                { "version": "1.1.0", "base_uri": format!("{uri}/sovd/v1") }
            ]
        })))
        .mount(&server)
        .await;
    let root = format!("{uri}/sovd");
    let c = SovdClient::discover_with(&root, SovdClient::builder(), |i| i.version == "1.1.0")
        .await
        .unwrap();
    assert!(c.base_url().path().ends_with("/sovd/v1/"));

    let err = SovdClient::discover_with(&root, SovdClient::builder(), |i| i.version == "9")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NoMatchingVersion { .. }));
}

#[test]
fn rejects_non_http_base_urls() {
    assert!(matches!(
        SovdClient::new("ftp://example.com/v1"),
        Err(Error::InvalidUrl { .. })
    ));
    assert!(matches!(
        SovdClient::new("not a url"),
        Err(Error::InvalidUrl { .. })
    ));
}
