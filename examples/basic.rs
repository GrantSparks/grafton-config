//! Run with `cargo run --example basic`, then again with `RUN_MODE=prod` or `APP_SERVER__PORT=1`.

use std::process::ExitCode;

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

fn load() -> Result<App, Error> {
    let config = Loader::new("examples/config").env_prefix("APP").load()?;
    let app = config.extract()?;
    config.deny_unused()?;
    Ok(app)
}

fn main() -> ExitCode {
    match load() {
        Ok(App { server }) => {
            println!("{}:{} at {}", server.host, server.port, server.url);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
