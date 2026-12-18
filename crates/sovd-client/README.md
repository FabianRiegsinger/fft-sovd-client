# sovd-client

Typed async Rust client for the SOVD (ISO 17978-3) REST API, read paths only:

| Area | Calls |
|------|-------|
| Discovery | `SovdClient::discover`, `version_info`, `server_capabilities` |
| Entities | `list_components`, `list_apps`, `list_areas`, `list_components_tagged`, `entity`, `subcomponents`, `hosts`, `contains` |
| Data | `list_data`, `read_data`, `read_data_with_schema`, `data_categories`, `data_groups` |
| Faults | `list_faults`, `get_fault` |
| Anything else | `get_json` |

Wire types mirror `opensovd-models` from
[eclipse-opensovd/opensovd-core](https://github.com/eclipse-opensovd/opensovd-core),
and lint rules follow the OpenSOVD Rust code style ADR.

```rust,no_run
use sovd_client::{EntityRef, FaultQuery, SovdClient};

# async fn run() -> sovd_client::Result<()> {
let client = SovdClient::discover("http://localhost:7690/sovd", SovdClient::builder()).await?;
let ecu = EntityRef::component("ecu");
for fault in client.list_faults(&ecu, &FaultQuery::default().severity(2)).await? {
    println!("{} {}", fault.code, fault.fault_name);
}
# Ok(())
# }
```

## Testing

`cargo test` runs offline tests against a stub server. To also run the
integration tests against the Eclipse OpenSOVD gateway with mock entities:

```sh
docker build -t fft-sovd-client/opensovd-gateway docker/opensovd-gateway
docker run --rm -d -p 7690:7690 fft-sovd-client/opensovd-gateway
SOVD_TEST_ROOT=http://127.0.0.1:7690/sovd cargo test -p sovd-client
```

## Assumptions to check

These come from how OpenSOVD behaves, not from the ISO text, which is not
public:

- `version_info()` on a versioned client looks for `version-info` one path
  level up (`.../sovd/v1` -> `.../sovd/version-info`).
- List filters repeat keys (`tags=a&tags=b`), and fault status filters are
  sent as `status[key]=value`.
- Not-found answers are `vendor-specific` errors with `vendor_code`
  `entity-not-found` or `resource-not-found`.
- No pagination: OpenSOVD returns whole collections.
