//! Clearing faults, shared by `fft-sovd faults clear` and the app's Clear
//! buttons.

use sovd_client::{EntityRef, FaultQuery, SovdClient};

/// Clears `codes` one by one, or, when `codes` is empty, every fault of the
/// entity (only those in `scope`, if given). Returns the cleared codes; for
/// "all" these are the faults listed just before clearing.
///
/// # Errors
/// Request or status errors, e.g. 501 when the server cannot clear faults
/// or 404 for an unknown code. Codes before a failing one stay cleared.
pub async fn clear(
    client: &SovdClient,
    entity: &EntityRef,
    codes: &[String],
    scope: Option<&str>,
) -> sovd_client::Result<Vec<String>> {
    if codes.is_empty() {
        let mut q = FaultQuery::default();
        if let Some(s) = scope {
            q = q.scope(s);
        }
        let before = client.list_faults(entity, &q).await?;
        client.clear_faults(entity, scope).await?;
        return Ok(before.into_iter().map(|f| f.code).collect());
    }
    for code in codes {
        client.clear_fault(entity, code).await?;
    }
    Ok(codes.to_vec())
}
