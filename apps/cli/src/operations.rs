//! `fft-sovd operations`: list, run and follow operations.

use std::cell::RefCell;
use std::io::Write;
use std::time::Duration;

use fft_core::operations::{parameters_from_pairs, run as run_operation, Outcome};
use serde_json::Value;
use sovd_client::{EntityRef, SovdClient};

use crate::table::Table;
use crate::{emit_json, CliError, OperationsCmd};

pub(crate) async fn run(
    client: &SovdClient,
    cmd: &OperationsCmd,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        OperationsCmd::List { entity } => {
            let ops = client.list_operations(&entity.0).await?;
            if json {
                return emit_json(out, &ops);
            }
            let mut t = Table::new(["ID", "NAME", "EXECUTION", "PROXIMITY PROOF"]);
            for o in &ops {
                t.row([
                    o.id.clone(),
                    o.name.clone(),
                    if o.asynchronous_execution {
                        "async"
                    } else {
                        "sync"
                    }
                    .to_owned(),
                    if o.proximity_proof_required {
                        "required"
                    } else {
                        "-"
                    }
                    .to_owned(),
                ]);
            }
            t.write(out)?;
        }
        OperationsCmd::Show { entity, id } => {
            emit_json(out, &client.get_operation(&entity.0, id).await?)?;
        }
        OperationsCmd::Run {
            entity,
            id,
            params,
            params_json,
            no_wait,
            poll_ms,
        } => {
            let parameters = match params_json {
                Some(raw) => Some(
                    serde_json::from_str::<Value>(raw)
                        .map_err(|e| CliError::Usage(format!("--params is not valid JSON: {e}")))?,
                ),
                None if params.is_empty() => None,
                None => Some(parameters_from_pairs(params)),
            };
            let poll = Duration::from_millis((*poll_ms).max(50));
            run_one(
                client,
                &entity.0,
                id,
                parameters.as_ref(),
                !no_wait,
                poll,
                json,
                out,
            )
            .await?;
        }
        OperationsCmd::Status {
            entity,
            id,
            execution,
        } => {
            let st = client.execution_status(&entity.0, id, execution).await?;
            if json {
                return emit_json(out, &st);
            }
            writeln!(out, "{id} {execution}: {}", st.status)?;
            if let Some(p) = &st.parameters {
                emit_json(out, p)?;
            }
            if let Some(e) = st.error_text() {
                writeln!(out, "error: {e}")?;
            }
        }
        OperationsCmd::Stop {
            entity,
            id,
            execution,
        } => {
            client.stop_execution(&entity.0, id, execution).await?;
            if json {
                return emit_json(out, &serde_json::json!({ "stopped": execution }));
            }
            writeln!(out, "Stopped {id} {execution}.")?;
        }
    }
    Ok(())
}

/// `operations run`: start, follow (Ctrl-C stops it on the server), print.
#[allow(clippy::too_many_arguments)]
async fn run_one(
    client: &SovdClient,
    entity: &EntityRef,
    id: &str,
    parameters: Option<&Value>,
    wait: bool,
    poll: Duration,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let seen = RefCell::new(None::<String>);
    let started = run_operation(client, entity, id, parameters, wait, poll, |exec, st| {
        *seen.borrow_mut() = Some(exec.to_owned());
        if !json && st.is_running() {
            eprint!(".");
        }
    });
    let outcome = tokio::select! {
        r = started => r?,
        _ = tokio::signal::ctrl_c() => {
            let exec = seen.borrow().clone();
            if let Some(exec) = exec {
                client.stop_execution(entity, id, &exec).await?;
                return Err(CliError::Operation(format!("{id} stopped ({exec})")));
            }
            return Err(CliError::Operation(format!("{id}: interrupted")));
        }
    };
    if !json && seen.borrow().is_some() {
        eprintln!();
    }
    print_outcome(out, id, &outcome, json)?;
    if outcome.failed() {
        return Err(CliError::Operation(format!(
            "{id} failed: {}",
            outcome.error.as_deref().unwrap_or("no reason given")
        )));
    }
    Ok(())
}

fn print_outcome(out: &mut impl Write, id: &str, o: &Outcome, json: bool) -> Result<(), CliError> {
    if json {
        return emit_json(out, o);
    }
    let exec = o
        .execution
        .as_deref()
        .map_or_else(String::new, |e| format!(" ({e})"));
    #[allow(clippy::cast_precision_loss)]
    let secs = o.elapsed_ms as f64 / 1000.0;
    writeln!(out, "{id}{exec}: {} after {secs:.1} s", o.status)?;
    if let Some(p) = &o.parameters {
        emit_json(out, p)?;
    }
    Ok(())
}
