#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod cli;
mod config;
mod engine;
mod error;
mod metrics;
mod provider;
mod session;
mod tools;
mod types;

use std::process::ExitCode;

use crate::cli::CliArgs;
use crate::config::Config;
use crate::error::RuyError;

fn run() -> Result<(), RuyError> {
    let args = CliArgs::parse_from(std::env::args().skip(1))?;

    if args.version {
        println!("ruy {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if args.help {
        println!("{}", CliArgs::usage());
        return Ok(());
    }

    if let Some(prompt) = &args.prompt {
        let config = Config::load(&args)?;
        println!(
            "ruy {} ready: prompt={prompt:?} config={config:?} reasoning={:?} max_turns={} json={}",
            env!("CARGO_PKG_VERSION"),
            args.reasoning,
            args.max_turns,
            args.json,
        );
        return Ok(());
    }

    println!(
        "ruy {} (use --prompt <TEXT> or --help)",
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
