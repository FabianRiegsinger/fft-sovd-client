//! End-to-end CLI runs against a stub SOVD server.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::similar_names)]

use clap::Parser;
use fft_sovd_cli::{run, Cli};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn server() -> MockServer {
    let s = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/sovd/version-info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "sovd_info": [{ "version": "1.1.0", "base_uri": format!("{}/sovd/v1", s.uri()) }]
        })))
        .mount(&s)
        .await;
    s
}

async fn fft_sovd(server: &MockServer, args: &[&str]) -> String {
    let url = format!("{}/sovd", server.uri());
    let mut argv = vec!["fft-sovd", "--url", url.as_str()];
    argv.extend_from_slice(args);
    let cli = Cli::try_parse_from(argv).unwrap();
    let mut out = Vec::new();
    run(&cli, &mut out).await.unwrap();
    String::from_utf8(out).unwrap()
}

#[tokio::test]
async fn lists_components_as_table_and_json() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "id": "hpc", "name": "High performance computer", "href": "x" },
            { "id": "ecu1", "name": "Engine", "href": "y", "tags": ["powertrain"] }
        ]})))
        .mount(&s)
        .await;

    let table = fft_sovd(&s, &["list", "components"]).await;
    assert_eq!(
        table,
        "ID    NAME                       TAGS\n\
         hpc   High performance computer\n\
         ecu1  Engine                     powertrain\n"
    );

    let out = fft_sovd(&s, &["list", "components", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[1]["id"], "ecu1");
}

#[tokio::test]
async fn faults_list_passes_filters_to_the_server() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/hpc/subcomponents/ecu1/faults"))
        .and(query_param("severity", "2"))
        .and(query_param("status[state]", "active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "code": "0x0A9B17", "display_code": "P0A9B", "fault_name": "Temp sensor", "severity": 1 }
        ]})))
        .expect(1)
        .mount(&s)
        .await;

    let out = fft_sovd(
        &s,
        &[
            "faults",
            "list",
            "components/hpc/ecu1",
            "--severity",
            "2",
            "--status",
            "state=active",
        ],
    )
    .await;
    assert!(out.contains("P0A9B  Temp sensor  1"), "{out}");
}

#[tokio::test]
async fn data_read_prints_the_value() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/apps/diag/data/vin"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "vin", "data": { "vin": "WDD123" } })),
        )
        .mount(&s)
        .await;
    let out = fft_sovd(&s, &["data", "read", "apps/diag", "vin"]).await;
    assert_eq!(out, "{\n  \"vin\": \"WDD123\"\n}\n");
}

#[tokio::test]
async fn data_values_reads_every_value_into_one_table() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/data"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "id": "sw.version", "name": "Software Version", "category": "identData" },
            { "id": "voltage", "name": "Supply Voltage", "category": "currentData" },
        ]})))
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/data/sw.version"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "sw.version", "data": { "value": "4.2.0" } })),
        )
        .mount(&s)
        .await;
    // voltage has no mock: the server answers 404 and the row shows the error.
    let out = fft_sovd(&s, &["data", "values", "components/bcm"]).await;
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].starts_with("ID"), "{out}");
    assert!(
        lines[1].starts_with("sw.version") && lines[1].ends_with("4.2.0"),
        "{out}"
    );
    assert!(
        lines[2].starts_with("voltage") && lines[2].contains("error:"),
        "{out}"
    );
    let json_out = fft_sovd(&s, &["data", "values", "components/bcm", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&json_out).unwrap();
    assert_eq!(v[0]["value"]["value"], "4.2.0");
    assert!(v[1]["error"].is_string());
}

#[tokio::test]
async fn overview_shows_version_and_fault_count_per_component() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "id": "bcm", "name": "Body Control Module", "href": "x" },
            { "id": "gw", "name": "Gateway", "href": "y" },
        ]})))
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/data/sw.version"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "sw.version", "data": { "value": "4.2.0" } })),
        )
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/faults"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "code": "P1", "fault_name": "One" },
            { "code": "P2", "fault_name": "Two" },
        ]})))
        .mount(&s)
        .await;
    let out = fft_sovd(&s, &["overview", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["swVersion"], "4.2.0");
    assert_eq!(v[0]["faults"], 2);
    assert!(
        v[1]["swVersion"].is_null() && v[1]["faults"].is_null(),
        "{out}"
    );
    let table = fft_sovd(&s, &["status"]).await;
    assert!(
        table.contains("2 components, 2 faults on 1 of them"),
        "{table}"
    );
}

#[tokio::test]
async fn faults_clear_one_or_all() {
    let s = server().await;
    Mock::given(method("DELETE"))
        .and(path("/sovd/v1/components/bcm/faults/B1001"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/faults"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "code": "B1001", "fault_name": "One" },
            { "code": "B1A20", "fault_name": "Two" },
        ]})))
        .mount(&s)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/sovd/v1/components/bcm/faults"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&s)
        .await;
    assert_eq!(
        fft_sovd(&s, &["faults", "clear", "components/bcm", "B1001"]).await,
        "Cleared 1 fault on components/bcm: B1001\n"
    );
    let out = fft_sovd(
        &s,
        &["faults", "clear", "components/bcm", "--all", "--json"],
    )
    .await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["cleared"], json!(["B1001", "B1A20"]));
}

#[tokio::test]
async fn operations_run_sync_and_async() {
    let s = server().await;
    Mock::given(method("POST"))
        .and(path(
            "/sovd/v1/components/bcm/operations/ecuReset/executions",
        ))
        .and(wiremock::matchers::body_json(
            json!({ "parameters": { "resetType": "hard" } }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "parameters": { "resetType": "hard" } })),
        )
        .mount(&s)
        .await;
    Mock::given(method("POST"))
        .and(path(
            "/sovd/v1/components/bcm/operations/selfTest/executions",
        ))
        .respond_with(
            ResponseTemplate::new(202).set_body_json(json!({ "id": "e1", "status": "running" })),
        )
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/sovd/v1/components/bcm/operations/selfTest/executions/e1",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({ "status": "completed", "parameters": { "result": "passed" } }),
            ),
        )
        .mount(&s)
        .await;
    let out = fft_sovd(
        &s,
        &[
            "operations",
            "run",
            "components/bcm",
            "ecuReset",
            "--param",
            "resetType=hard",
            "--json",
        ],
    )
    .await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["status"], "completed");
    assert_eq!(v["parameters"]["resetType"], "hard");
    let out = fft_sovd(
        &s,
        &[
            "operations",
            "run",
            "components/bcm",
            "selfTest",
            "--poll-ms",
            "50",
            "--json",
        ],
    )
    .await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["execution"], "e1");
    assert_eq!(v["parameters"]["result"], "passed");
}

#[tokio::test]
async fn server_errors_surface_as_errors() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/nope"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error_code": "vendor-specific", "vendor_code": "entity-not-found", "message": "no such entity"
        })))
        .mount(&s)
        .await;
    let url = format!("{}/sovd", s.uri());
    let cli = Cli::try_parse_from(["fft-sovd", "-u", &url, "entity", "components/nope"]).unwrap();
    let err = run(&cli, &mut Vec::new()).await.unwrap_err();
    assert!(err.to_string().contains("no such entity"), "{err}");
}

#[tokio::test]
async fn sw_version_reads_the_component_version() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components/bcm/data/sw.version"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id": "sw.version", "data": { "value": "2.4.1" } })),
        )
        .mount(&s)
        .await;
    assert_eq!(fft_sovd(&s, &["sw-version", "bcm"]).await, "2.4.1\n");
    let out = fft_sovd(&s, &["sw-version", "components/bcm", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["swVersion"], "2.4.1");
    // No sw.version resource: "unknown", not an error.
    assert_eq!(fft_sovd(&s, &["sw-version", "tcu"]).await, "unknown\n");
}

#[tokio::test]
async fn config_set_get_show_use_the_settings_file() {
    let dir = std::env::temp_dir().join(format!("fft-sovd-config-{}", std::process::id()));
    let file = dir.join("settings.json");
    // The only test that touches FFT_SOVD_CONFIG.
    std::env::set_var("FFT_SOVD_CONFIG", &file);
    // Keep test tokens out of the developer's Keychain / keyring.
    std::env::set_var("FFT_SOVD_NO_KEYRING", "1");
    let run_cfg = |args: &[&str]| {
        let mut argv = vec!["fft-sovd", "config"];
        argv.extend_from_slice(args);
        let cli = Cli::try_parse_from(argv).unwrap();
        async move {
            let mut out = Vec::new();
            run(&cli, &mut out)
                .await
                .map(|()| String::from_utf8(out).unwrap())
        }
    };
    assert_eq!(
        run_cfg(&["path"]).await.unwrap().trim(),
        file.display().to_string()
    );
    assert_eq!(
        run_cfg(&["set", "connection.timeoutSecs", "9"])
            .await
            .unwrap(),
        "connection.timeoutSecs = 9\n"
    );
    assert_eq!(
        run_cfg(&["get", "connection.timeoutSecs"]).await.unwrap(),
        "9\n"
    );
    assert!(run_cfg(&["show"]).await.unwrap().contains("flash.uploadTo"));
    assert!(run_cfg(&["set", "nope", "1"]).await.is_err());
    run_cfg(&["reset"]).await.unwrap();
    assert_eq!(
        run_cfg(&["get", "connection.timeoutSecs"]).await.unwrap(),
        "30\n"
    );

    // Saved servers live in the same file and survive `config reset`.
    let run_any = |args: &[&str]| {
        let mut argv = vec!["fft-sovd"];
        argv.extend_from_slice(args);
        let cli = Cli::try_parse_from(argv).unwrap();
        async move {
            let mut out = Vec::new();
            run(&cli, &mut out)
                .await
                .map(|()| String::from_utf8(out).unwrap())
        }
    };
    assert_eq!(
        run_any(&[
            "servers",
            "add",
            "gw",
            "http://10.0.0.5:7690/sovd",
            "--token",
            "s3",
            "--upload-to",
            "apps/ota_manager"
        ])
        .await
        .unwrap(),
        "Saved server gw: http://10.0.0.5:7690/sovd\n"
    );
    let list = run_any(&["servers", "list"]).await.unwrap();
    assert!(
        list.contains("gw    http://10.0.0.5:7690/sovd  (set, plain text)  apps/ota_manager"),
        "{list}"
    );
    assert!(!list.contains("s3"), "tokens are never printed");
    run_cfg(&["reset"]).await.unwrap();
    assert!(run_any(&["servers", "ls"]).await.unwrap().contains("gw"));
    assert!(run_any(&["--server", "nope", "info"]).await.is_err());
    run_any(&["servers", "rm", "gw"]).await.unwrap();
    assert!(run_any(&["servers", "rm", "gw"]).await.is_err());

    std::env::remove_var("FFT_SOVD_CONFIG");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn updates_list_and_prune() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/updates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": ["a", "b"] })))
        .mount(&s)
        .await;
    for (id, status) in [("a", "completed"), ("b", "inProgress")] {
        Mock::given(method("GET"))
            .and(path(format!("/sovd/v1/updates/{id}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "id": id, "update_name": "fw.bin", "size": 10 })),
            )
            .mount(&s)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/sovd/v1/updates/{id}/status")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "phase": "execute", "status": status, "progress": 40 })),
            )
            .mount(&s)
            .await;
    }
    Mock::given(method("DELETE"))
        .and(path("/sovd/v1/updates/a"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&s)
        .await;

    let list = fft_sovd(&s, &["--no-config", "updates", "list"]).await;
    assert!(list.contains("execute completed"), "{list}");
    assert!(list.contains("execute inProgress 40%"), "{list}");
    let pruned = fft_sovd(&s, &["--no-config", "updates", "prune"]).await;
    assert_eq!(pruned, "Deleted 1 finished update, 1 left\n");
}

#[tokio::test]
async fn log_show_reads_back_what_a_run_wrote() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .mount(&s)
        .await;
    let dir = std::env::temp_dir().join(format!("fft-sovd-log-{}", std::process::id()));
    let file = dir.join("activity.log");
    let file_arg = file.display().to_string();
    fft_sovd(
        &s,
        &["--no-config", "--log-file", &file_arg, "list", "components"],
    )
    .await;

    let read = |args: &[&str]| {
        let mut argv = vec![
            "fft-sovd",
            "--no-config",
            "--log-file",
            file_arg.as_str(),
            "log",
        ];
        argv.extend_from_slice(args);
        let cli = Cli::try_parse_from(argv).unwrap();
        async move {
            let mut out = Vec::new();
            run(&cli, &mut out).await.unwrap();
            String::from_utf8(out).unwrap()
        }
    };
    assert_eq!(read(&["path"]).await.trim(), file_arg);
    let table = read(&["show"]).await;
    assert!(
        table.contains("cli usage   list components -> ok"),
        "{table}"
    );
    let json = read(&["show", "-n", "1", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(json.trim()).unwrap();
    assert_eq!(v["source"], "cli");
    assert_eq!(v["category"], "usage");
    assert!(read(&["show", "--category", "profile"])
        .await
        .starts_with("No matching log entries"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn bulk_data_list_and_delete() {
    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/apps/update-example/bulk-data"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": ["updates"] })))
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/apps/update-example/bulk-data/updates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [
            { "id": "fw.bin", "mimetype": "application/octet-stream", "size": 300_000 }
        ]})))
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

    let table = fft_sovd(&s, &["--no-config", "bulk-data", "list"]).await;
    assert_eq!(
        table,
        "CATEGORY  ID      SIZE    CREATED  HASH\nupdates   fw.bin  293 KB\n"
    );
    let out = fft_sovd(&s, &["--no-config", "files", "ls", "updates", "--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["category"], "updates");
    assert_eq!(v[0]["size"], 300_000);
    assert_eq!(
        fft_sovd(&s, &["--no-config", "bulk-data", "rm", "updates", "fw.bin"]).await,
        "Deleted updates/fw.bin\n"
    );
}

#[tokio::test]
async fn diff_compares_two_snapshot_files() {
    let dir = std::env::temp_dir().join(format!("fft-sovd-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = |sw: &str, faults: serde_json::Value| {
        json!({
            "takenAt": "2026-12-19T08:00:00.000Z", "entity": "components/bcm",
            "capabilities": { "id": "bcm", "data": "/d" }, "swVersion": sw,
            "data": [{ "id": "sw.version", "name": "Software Version", "category": "identData", "value": sw }],
            "faults": faults
        })
    };
    let a = dir.join("a.json");
    let b = dir.join("b.json");
    std::fs::write(
        &a,
        snap("1.0", json!([{ "code": "B1", "fault_name": "Door" }])).to_string(),
    )
    .unwrap();
    std::fs::write(&b, snap("1.1", json!([])).to_string()).unwrap();
    let run_diff = |extra: &[&str]| {
        let mut argv = vec![
            "fft-sovd".to_owned(),
            "--no-config".to_owned(),
            "diff".to_owned(),
            a.display().to_string(),
            b.display().to_string(),
        ];
        argv.extend(extra.iter().map(|s| (*s).to_owned()));
        let cli = Cli::try_parse_from(argv).unwrap();
        async move {
            let mut out = Vec::new();
            let r = run(&cli, &mut out).await;
            (r.is_ok(), String::from_utf8(out).unwrap())
        }
    };
    let (ok, text) = run_diff(&[]).await;
    assert!(ok);
    assert!(text.contains("~ software   1.0 -> 1.1"), "{text}");
    assert!(text.contains("- fault    B1 (Door)"), "{text}");
    assert!(text.ends_with("3 differences\n"), "{text}");
    let (ok, _) = run_diff(&["--exit-code"]).await;
    assert!(!ok, "--exit-code fails when snapshots differ");
    let (_, j) = run_diff(&["--json"]).await;
    let v: serde_json::Value = serde_json::from_str(&j).unwrap();
    assert_eq!(v["faults"][0]["change"], "removed");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn batch_dry_run_resolves_the_plan_without_a_server() {
    let dir = std::env::temp_dir().join(format!("fft-sovd-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bcm.bin"), b"x").unwrap();
    std::fs::write(dir.join("tcu.bin"), b"y").unwrap();
    let plan = dir.join("plan.json");
    std::fs::write(
        &plan,
        json!({
            "name": "line 3",
            "defaults": { "uploadTo": "apps/ota", "mode": "automated" },
            "steps": [
                { "package": "bcm.bin", "target": "bcm", "expectVersion": "2.0" },
                { "package": "tcu.bin", "target": "tcu", "uploadTo": "components/tcu" }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let run_batch = |extra: &[&str]| {
        let mut argv = vec![
            "fft-sovd".to_owned(),
            "--no-config".to_owned(),
            "batch".to_owned(),
            plan.display().to_string(),
            "--dry-run".to_owned(),
        ];
        argv.extend(extra.iter().map(|s| (*s).to_owned()));
        let cli = Cli::try_parse_from(argv).unwrap();
        async move {
            let mut out = Vec::new();
            run(&cli, &mut out)
                .await
                .map(|()| String::from_utf8(out).unwrap())
        }
    };
    let table = run_batch(&[]).await.unwrap();
    assert!(table.starts_with("line 3\n"), "{table}");
    assert!(
        table.contains("bcm.bin  apps/ota        vehicle     automated  2.0"),
        "{table}"
    );
    assert!(table.contains("tcu.bin  components/tcu"), "{table}");
    assert!(
        table.ends_with("2 steps; stop after a failure.\n"),
        "{table}"
    );

    let v: serde_json::Value =
        serde_json::from_str(&run_batch(&["--json"]).await.unwrap()).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[1]["uploadTo"]["kind"], "component");

    std::fs::remove_file(dir.join("tcu.bin")).unwrap();
    let err = run_batch(&[]).await.unwrap_err().to_string();
    assert!(err.contains("step 2") && err.contains("not found"), "{err}");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn flash_blocks_flashes_each_block_of_an_archive_in_order() {
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::path_regex;

    let dir = tempfile_dir("blocks");
    let src = dir.join("release");
    std::fs::create_dir_all(&src).unwrap();
    for (i, b) in ["0x03", "0x01", "0x1A", "0x02", "0x40"].iter().enumerate() {
        std::fs::write(
            src.join(format!("BCM_8W0907_{b}.hex")),
            hex_at(u16::try_from(i).unwrap() * 0x100),
        )
        .unwrap();
    }
    std::fs::write(src.join("readme.txt"), b"notes").unwrap();
    let archive = dir.join("release.tar.gz");
    let ok = std::process::Command::new("tar")
        .args([
            "czf",
            archive.to_str().unwrap(),
            "-C",
            dir.to_str().unwrap(),
            "release",
        ])
        .status()
        .unwrap();
    assert!(ok.success());

    let s = server().await;
    let names = Arc::new(Mutex::new(Vec::<String>::new()));
    let phases = Arc::new(Mutex::new(
        std::collections::HashMap::<String, String>::new(),
    ));
    Mock::given(method("POST"))
        .and(path_regex(
            r"^/sovd/v1/apps/update-example/bulk-data/updates$",
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "f" })))
        .mount(&s)
        .await;
    let seen = Arc::clone(&names);
    Mock::given(method("POST"))
        .and(path("/sovd/v1/updates"))
        .respond_with(move |r: &wiremock::Request| {
            let m: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
            seen.lock()
                .unwrap()
                .push(m["update_name"].as_str().unwrap_or_default().to_owned());
            ResponseTemplate::new(201).set_body_json(json!({ "id": m["id"] }))
        })
        .mount(&s)
        .await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/updates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .mount(&s)
        .await;
    let set = Arc::clone(&phases);
    Mock::given(method("PUT"))
        .and(path_regex(r"^/sovd/v1/updates/[^/]+/(prepare|execute)$"))
        .respond_with(move |r: &wiremock::Request| {
            let parts: Vec<&str> = r.url.path().rsplit('/').take(2).collect();
            set.lock()
                .unwrap()
                .insert(parts[1].to_owned(), parts[0].to_owned());
            ResponseTemplate::new(202)
        })
        .mount(&s)
        .await;
    let get = Arc::clone(&phases);
    Mock::given(method("GET"))
        .and(path_regex(r"^/sovd/v1/updates/[^/]+/status$"))
        .respond_with(move |r: &wiremock::Request| {
            let id = r.url.path().rsplit('/').nth(1).unwrap().to_owned();
            let phase = get.lock().unwrap().get(&id).cloned().unwrap_or_default();
            ResponseTemplate::new(200)
                .set_body_json(json!({ "phase": phase, "status": "completed", "progress": 100 }))
        })
        .mount(&s)
        .await;

    let out = fft_sovd(
        &s,
        &[
            "--no-config",
            "flash-blocks",
            archive.to_str().unwrap(),
            "-t",
            "bcm",
            "--no-version-check",
            "--expect-blocks",
            "01,02,03,1A,40",
        ],
    )
    .await;
    assert!(
        out.contains("1  0x01   release/BCM_8W0907_0x01.hex"),
        "{out}"
    );
    assert!(out.contains("ignored  release/readme.txt"), "{out}");
    assert!(out.contains("5 completed, 0 failed, 0 skipped"), "{out}");
    assert_eq!(
        *names.lock().unwrap(),
        [
            "bcm block 0x01 (BCM_8W0907_0x01.hex)",
            "bcm block 0x02 (BCM_8W0907_0x02.hex)",
            "bcm block 0x03 (BCM_8W0907_0x03.hex)",
            "bcm block 0x1A (BCM_8W0907_0x1A.hex)",
            "bcm block 0x40 (BCM_8W0907_0x40.hex)",
        ]
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn flash_blocks_refuses_an_unclear_mapping() {
    let dir = tempfile_dir("blocks-bad");
    for n in ["BCM_0x01.hex", "BCM_0x01_copy.hex", "BCM_app.hex"] {
        std::fs::write(dir.join(n), b":00000001FF\n").unwrap();
    }
    let cli = Cli::try_parse_from([
        "fft-sovd",
        "--no-config",
        "flash-blocks",
        dir.to_str().unwrap(),
        "-t",
        "bcm",
        "--dry-run",
    ])
    .unwrap();
    let mut out = Vec::new();
    let err = run(&cli, &mut out).await.unwrap_err().to_string();
    let out = String::from_utf8(out).unwrap();
    assert!(err.contains("block 0x01 is in more than one file"), "{err}");
    assert!(err.contains("BCM_app.hex: no hex block id"), "{err}");
    assert!(out.contains("?      BCM_app.hex"), "{out}");
    let _ = std::fs::remove_dir_all(dir);
}

fn tempfile_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("fft-sovd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Intel HEX with one data byte at `addr`.
fn hex_at(addr: u16) -> String {
    let [hi, lo] = addr.to_be_bytes();
    let rec = [1u8, hi, lo, 0, 0x42];
    let sum = rec.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    let body: String = rec
        .iter()
        .chain(std::iter::once(&0u8.wrapping_sub(sum)))
        .fold(String::new(), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02X}");
            acc
        });
    format!(":{body}\n:00000001FF\n")
}

#[tokio::test]
async fn flash_blocks_needs_yes_for_guessed_ids() {
    let dir = tempfile_dir("blocks-guess");
    for (i, n) in ["BCM_01.hex", "BCM_02.hex"].iter().enumerate() {
        std::fs::write(dir.join(n), hex_at(u16::try_from(i).unwrap() * 0x10)).unwrap();
    }
    let cli = Cli::try_parse_from([
        "fft-sovd",
        "--url",
        "http://127.0.0.1:9/sovd",
        "--no-discover",
        "--no-config",
        "flash-blocks",
        dir.to_str().unwrap(),
        "-t",
        "bcm",
    ])
    .unwrap();
    let mut out = Vec::new();
    let e = run(&cli, &mut out).await.unwrap_err();
    assert_eq!(e.exit_code(), fft_sovd_cli::exit::USAGE);
    let err = e.to_string();
    assert!(err.contains("guessed from the file names"), "{err}");
    assert!(err.contains("--yes"), "{err}");
    let table = String::from_utf8(out).unwrap();
    assert!(table.contains("id guessed from name"), "{table}");
    assert!(table.contains("0x00000000-0x00000000"), "{table}");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn exit_codes_tell_connection_and_server_errors_apart() {
    let cli = Cli::try_parse_from([
        "fft-sovd",
        "--url",
        "http://127.0.0.1:9/sovd/v1",
        "--no-discover",
        "--no-config",
        "--timeout",
        "2",
        "list",
        "components",
    ])
    .unwrap();
    let e = run(&cli, &mut Vec::new()).await.unwrap_err();
    assert_eq!(e.exit_code(), fft_sovd_cli::exit::CONNECTION, "{e}");

    let s = server().await;
    Mock::given(method("GET"))
        .and(path("/sovd/v1/components"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&s)
        .await;
    let url = format!("{}/sovd", s.uri());
    let cli = Cli::try_parse_from([
        "fft-sovd",
        "--url",
        &url,
        "--no-config",
        "list",
        "components",
    ])
    .unwrap();
    let e = run(&cli, &mut Vec::new()).await.unwrap_err();
    assert_eq!(e.exit_code(), fft_sovd_cli::exit::SERVER, "{e}");

    let cli = Cli::try_parse_from([
        "fft-sovd",
        "--url",
        &url,
        "--no-config",
        "--ca-cert",
        "/no/such/ca.pem",
        "list",
        "components",
    ])
    .unwrap();
    let e = run(&cli, &mut Vec::new()).await.unwrap_err();
    assert_eq!(e.exit_code(), fft_sovd_cli::exit::USAGE, "{e}");
    assert!(e.to_string().contains("CA certificate"), "{e}");
}
