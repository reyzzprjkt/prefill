#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod cli;
mod config;
mod config_store;
mod engine;
mod error;
mod headless;
mod metrics;
mod presets;
mod provider;
mod session;
mod tools;
mod tui;
mod types;

use std::process::ExitCode;

use crate::cli::CliArgs;
use crate::config::Config;
use crate::error::RuyError;

fn run() -> Result<ExitCode, RuyError> {
    let args = CliArgs::parse_from(std::env::args().skip(1))?;

    if args.version {
        println!("ruy {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }

    if args.help {
        println!("{}", CliArgs::usage());
        return Ok(ExitCode::SUCCESS);
    }

    let code = if let Some(prompt) = &args.prompt {
        let config = Config::load(&args)?;
        headless::run_headless(&args, &config, prompt)?
    } else {
        let config = match Config::load(&args) {
            Ok(cfg) => Some(cfg),
            Err(RuyError::MissingApiKey { .. }) => None,
            Err(err) => return Err(err),
        };
        tui::run_tui(&args, config.as_ref())?
    };
    Ok(ExitCode::from(code))
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
