pub mod dev;
pub mod distribution;

use crate::error::{CliError, CliResult};
use serde::Serialize;

pub fn print_json<T: Serialize>(value: &T) -> CliResult<()> {
    let s = serde_json::to_string_pretty(value)
        .map_err(|e| CliError::new(format!("JSON serialization failed: {e}")))?;
    println!("{s}");
    Ok(())
}
