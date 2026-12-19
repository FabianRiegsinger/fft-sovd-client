//! `fft-sovd data values`: every data value of an entity as one table,
//! optionally re-read every few seconds (`--watch`).

use std::io::Write;
use std::time::{Duration, SystemTime};

use fft_core::activity::timestamp;
use fft_core::snapshot::{read_values, DataEntry};
use sovd_client::{DataQuery, EntityRef, SovdClient};

use crate::table::Table;
use crate::CliError;

pub(crate) async fn run(
    client: &SovdClient,
    entity: &EntityRef,
    query: &DataQuery,
    watch: Option<u64>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let Some(secs) = watch else {
        let values = read_values(client, entity, query).await?;
        return if json {
            serde_json::to_writer_pretty(&mut *out, &values)?;
            writeln!(out)?;
            Ok(())
        } else {
            Ok(write_table(out, &values)?)
        };
    };
    let every = Duration::from_secs(secs.max(1));
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    loop {
        let values = read_values(client, entity, query).await?;
        if json {
            serde_json::to_writer(&mut *out, &values)?;
            writeln!(out)?;
        } else {
            let at = timestamp(SystemTime::now());
            writeln!(
                out,
                "{} every {}s, Ctrl-C to stop",
                at.get(11..19).unwrap_or(&at),
                every.as_secs()
            )?;
            write_table(out, &values)?;
            writeln!(out)?;
        }
        out.flush()?;
        tokio::select! {
            _ = &mut ctrl_c => return Ok(()),
            () = tokio::time::sleep(every) => {}
        }
    }
}

fn write_table(out: &mut impl Write, values: &[DataEntry]) -> std::io::Result<()> {
    let mut t = Table::new(["ID", "NAME", "CATEGORY", "VALUE"]);
    for v in values {
        t.row([
            v.meta.id.clone(),
            v.meta.name.clone(),
            v.meta.category.as_str().to_owned(),
            value_text(v),
        ]);
    }
    t.write(out)
}

/// The value as the desktop app's data table shows it (see `valueText` in
/// api.ts); a failed read as `error: ...`.
pub(crate) fn value_text(v: &DataEntry) -> String {
    match (&v.value, &v.error) {
        (Some(value), _) => plain(value),
        (None, Some(e)) => format!("error: {e}"),
        (None, None) => String::new(),
    }
}

/// Objects with one key are unwrapped (`{"value": 12.6}` -> `12.6`), lists
/// of scalars joined with `, `, strings unquoted, the rest compact JSON.
fn plain(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Object(o) if o.len() == 1 => o.values().next().map_or_else(String::new, plain),
        Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => {
            a.iter().map(plain).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::plain;
    use serde_json::json;

    #[test]
    fn plain_matches_the_app() {
        assert_eq!(plain(&json!({"value": 12.6})), "12.6");
        assert_eq!(plain(&json!({"value": "4.2.0"})), "4.2.0");
        assert_eq!(plain(&json!([1, "a", true])), "1, a, true");
        assert_eq!(plain(&json!({"a": 1, "b": 2})), r#"{"a":1,"b":2}"#);
        assert_eq!(plain(&json!(null)), "");
    }
}
