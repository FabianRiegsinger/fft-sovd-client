//! Flashes one package and prints each progress event.
//!
//! ```sh
//! cargo run -p sovd-client --example flash -- \
//!     http://127.0.0.1:7690/sovd/v1 fw.bin bcm [stepwise|automated]
//! ```

use std::sync::Arc;

use sovd_client::flash::{run_flash, software_version, FlashMode, FlashPlan};
use sovd_client::{EntityRef, SovdClient};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [base, package, target, rest @ ..] = args.as_slice() else {
        eprintln!("usage: flash <base-url> <package> <target-entity> [stepwise|automated]");
        std::process::exit(2);
    };
    let mode = match rest.first().map(String::as_str) {
        Some("automated") => FlashMode::Automated,
        _ => FlashMode::Stepwise,
    };
    let client = SovdClient::builder().base_url(base.as_str()).build()?;
    let plan = FlashPlan {
        package: package.into(),
        upload_to: EntityRef::app("update-example"),
        category: "updates".into(),
        update_id: None,
        update_name: None,
        target_entity: target.clone(),
        updates_entity: None,
        mode,
        poll_interval_ms: 250,
        phase_timeout_secs: Some(300),
        lost_contact_secs: 120,
        cleanup: true,
        validate_hex: true,
        file_signature: None,
    };
    let sink = Arc::new(|e: sovd_client::flash::FlashEvent| {
        let ents: Vec<String> = e
            .entities
            .iter()
            .map(|p| format!("{}={:?}/{}%", p.entity, p.status, p.progress.unwrap_or(0)))
            .collect();
        println!(
            "{:>5.1}% {:<12} {} {}",
            e.overall_percent,
            format!("{:?}", e.stage),
            e.message.unwrap_or_default(),
            ents.join(" ")
        );
    });
    let ecu = EntityRef::component(target.as_str());
    let before = software_version(&client, &ecu).await?;
    let result = run_flash(&client, &plan, CancellationToken::new(), sink).await;
    let after = software_version(&client, &ecu).await?;
    println!("software version: {before:?} -> {after:?}");
    println!("done: {}", result?);
    Ok(())
}
