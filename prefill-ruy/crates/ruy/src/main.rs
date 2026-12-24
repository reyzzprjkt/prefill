#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod cli;
mod config;
mod engine;
mod error;
mod headless;
mod metrics;
mod provider;
mod session;
mod tools;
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

    if let Some(prompt) = &args.prompt {
        let config = Config::load(&args)?;
        let code = headless::run_headless(&args, &config, prompt)?;
        return Ok(ExitCode::from(code));
    }

    println!(
        "ruy {} (use --prompt <TEXT> or --help)",
        env!("CARGO_PKG_VERSION")
    );
    Ok(ExitCode::SUCCESS)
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
