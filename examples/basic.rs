//! Run with `cargo run --example basic`, then again with `RUN_MODE=prod` or `APP_SERVER__PORT=1`.

use grafton_config::{Error, Loader};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct App {
    server: Server,
}

#[derive(Debug, Deserialize)]
struct Server {
    host: String,
    port: u16,
    url: String,
}

fn main() -> Result<(), Error> {
    let config = Loader::new("examples/config").env_prefix("APP").load()?;
    let app: App = config.extract()?;
    config.deny_unused()?;
    println!(
        "{}:{} at {}",
        app.server.host, app.server.port, app.server.url
    );
    Ok(())
}
