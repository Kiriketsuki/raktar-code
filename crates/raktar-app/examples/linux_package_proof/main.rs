//! Verifies and proves the Linux x64 release package under Xvfb.

mod parse;
mod runner;
#[cfg(test)]
mod tests;
mod verify;
mod x11;

use std::path::PathBuf;
use std::process::ExitCode;

use crate::runner::{ProofMode, RunConfig, run_proof};
use crate::verify::verify_package;

pub(crate) const EXIT_OK: u8 = 0;
pub(crate) const EXIT_FAILED: u8 = 1;
pub(crate) const EXIT_USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run_cli(&args))
}

pub(crate) fn run_cli(args: &[String]) -> u8 {
    let Some((subcommand, rest)) = args.split_first() else {
        print_usage();
        return EXIT_USAGE_ERROR;
    };
    match subcommand.as_str() {
        "verify-package" => run_verify_package(rest),
        "run" => run_proof_cli(rest),
        other => {
            eprintln!("unknown subcommand: {other}");
            print_usage();
            EXIT_USAGE_ERROR
        }
    }
}

fn print_usage() {
    eprintln!("usage: linux_package_proof verify-package <archive.tar.gz> <app-dir>");
    eprintln!(
        "       linux_package_proof run --mode <picture|startup> --app-dir <dir> --check-bin <bin> --out-dir <dir> --work-dir <dir>"
    );
}

fn run_verify_package(args: &[String]) -> u8 {
    let [archive_arg, app_dir_arg] = args else {
        print_usage();
        return EXIT_USAGE_ERROR;
    };
    match verify_package(&PathBuf::from(archive_arg), &PathBuf::from(app_dir_arg)) {
        Ok(()) => EXIT_OK,
        Err(message) => {
            eprintln!("verify_error={message}");
            EXIT_FAILED
        }
    }
}

fn run_proof_cli(args: &[String]) -> u8 {
    let config = match parse_run_args(args) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{message}");
            print_usage();
            return EXIT_USAGE_ERROR;
        }
    };
    match run_proof(&config) {
        Ok(()) => EXIT_OK,
        Err(message) => {
            eprintln!("proof_error={message}");
            EXIT_FAILED
        }
    }
}

pub(crate) fn parse_run_args(args: &[String]) -> Result<RunConfig, String> {
    let mut mode = None;
    let mut app_dir = None;
    let mut check_bin = None;
    let mut out_dir = None;
    let mut work_dir = None;
    let mut idx = 0usize;
    while idx < args.len() {
        let flag = args[idx].as_str();
        let value = args
            .get(idx + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--mode" => mode = Some(parse_mode(value)?),
            "--app-dir" => app_dir = Some(PathBuf::from(value)),
            "--check-bin" => check_bin = Some(PathBuf::from(value)),
            "--out-dir" => out_dir = Some(PathBuf::from(value)),
            "--work-dir" => work_dir = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag: {other}")),
        }
        idx += 2;
    }
    Ok(RunConfig {
        mode: mode.ok_or_else(|| "missing --mode".to_string())?,
        app_dir: app_dir.ok_or_else(|| "missing --app-dir".to_string())?,
        check_bin: check_bin.ok_or_else(|| "missing --check-bin".to_string())?,
        out_dir: out_dir.ok_or_else(|| "missing --out-dir".to_string())?,
        work_dir: work_dir.ok_or_else(|| "missing --work-dir".to_string())?,
    })
}

fn parse_mode(value: &str) -> Result<ProofMode, String> {
    match value {
        "picture" => Ok(ProofMode::Picture),
        "startup" => Ok(ProofMode::Startup),
        other => Err(format!("invalid mode: {other}")),
    }
}
