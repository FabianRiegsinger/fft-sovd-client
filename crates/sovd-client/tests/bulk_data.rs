//! Bulk-data browsing against a stub that answers like OpenSOVD's
//! `routes/bulk_data.rs`.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;
use sovd_client::{EntityRef, SovdClient};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(s: &MockServer) -> SovdClient {
    SovdClient::new(&format!("{}/sovd/v1", s.uri())).unwrap()
}

#[tokio::test]
async fn lists_downloads_and_deletes() {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/apps/update-example/bulk-data"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "items": ["updates", "logs"] })),
        )
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/apps/update-example/bulk-data/updates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "id": "fw.bin", "mimetype": "application/octet-stream", "size": 5,
              "creation_date": "2026-12-19T08:00:00Z", "hash": "abc", "hash_algorithm": "sha256" }
        ]})))
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/sovd/v1/apps/update-example/bulk-data/updates/fw.bin",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello".to_vec()))
        .mount(&s)
        .await;
    Mock::given(method("DELETE"))
        .and(path(
            "/sovd/v1/apps/update-example/bulk-data/updates/fw.bin",
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&s)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/sovd/v1/apps/update-example/bulk-data/logs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deleted_ids": ["a.log"],
            "errors": [{ "id": "b.log", "error": { "error_code": "vendor-specific", "message": "locked" } }]
        })))
        .mount(&s)
        .await;

    let c = client(&s);
    let app = EntityRef::app("update-example");
    assert_eq!(
        c.bulk_data_categories(&app).await.unwrap(),
        ["updates", "logs"]
    );
    let files = c.list_bulk_data(&app, "updates").await.unwrap();
    assert_eq!(files[0].id, "fw.bin");
    assert_eq!(files[0].size, Some(5));

    let dir = std::env::temp_dir().join(format!("sovd-bulk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("fw.bin");
    let seen = std::sync::Mutex::new(0u64);
    let progress = |n: u64, _total: Option<u64>| *seen.lock().unwrap() = n;
    let n = c
        .download_bulk_data(&app, "updates", "fw.bin", &dest, Some(&progress))
        .await
        .unwrap();
    assert_eq!(n, 5);
    assert_eq!(*seen.lock().unwrap(), 5);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello");

    c.delete_bulk_data(&app, "updates", "fw.bin").await.unwrap();
    let r = c.delete_bulk_data_category(&app, "logs").await.unwrap();
    assert_eq!(r.deleted_ids, ["a.log"]);
    assert_eq!(r.errors[0].id, "b.log");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn failed_download_leaves_no_file() {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/bulk-data/updates/nope"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error_code": "resource-not-found", "message": "no such bulk data"
        })))
        .mount(&s)
        .await;
    let dest = std::env::temp_dir().join(format!("sovd-bulk-missing-{}", std::process::id()));
    let err = client(&s)
        .download_bulk_data(&EntityRef::component("bcm"), "updates", "nope", &dest, None)
        .await
        .unwrap_err();
    assert_eq!(err.status().map(|s| s.as_u16()), Some(404));
    assert!(!dest.exists());
}
