#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod cli;
mod config;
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

    let config = Config::load(&args)?;
    let code = if let Some(prompt) = &args.prompt {
        headless::run_headless(&args, &config, prompt)?
    } else {
        tui::run_tui(&args, &config)?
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
