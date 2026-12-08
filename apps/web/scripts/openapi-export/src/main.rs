//! Writes `candela_server::openapi::ApiDoc` as pretty JSON to stdout.

#![forbid(unsafe_code)]

use utoipa::OpenApi;

fn main() -> Result<(), serde_json::Error> {
    let doc = candela_server::openapi::ApiDoc::openapi();
    println!("{}", serde_json::to_string_pretty(&doc)?);
    Ok(())
}
