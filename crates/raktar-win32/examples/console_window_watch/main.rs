//! Event-driven Windows console window watcher and log checker for window runs.

mod model;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win32_hook;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use crate::model::{
    filter_sightings, parse_handle_list, parse_sightings_log, verify_self_test_result,
};

pub(crate) const EXIT_OK: u8 = 0;
pub(crate) const EXIT_FAILED: u8 = 1;
pub(crate) const EXIT_USAGE: u8 = 2;
const DEFAULT_FLASH_HOLD_MS: u64 = 10;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run_cli(&args))
}

pub(crate) fn run_cli(args: &[String]) -> u8 {
    let Some((subcommand, rest)) = args.split_first() else {
        print_usage();
        return EXIT_USAGE;
    };
    match subcommand.as_str() {
        "watch" => run_watch_cli(rest),
        "list-visible" => run_list_visible_cli(rest),
        "flash-console" => run_flash_console_cli(rest),
        "flash-child" => run_flash_child_cli(rest),
        "check-log" => run_check_log_cli(rest),
        "verify-self-test" => run_verify_self_test_cli(rest),
        other => {
            eprintln!("unknown subcommand: {other}");
            print_usage();
            EXIT_USAGE
        }
    }
}

fn print_usage() {
    eprintln!(
        "usage: console_window_watch <watch|list-visible|flash-console|flash-child|check-log|verify-self-test> ..."
    );
}

fn run_watch_cli(args: &[String]) -> u8 {
    let (ready, stop, log) = match parse_watch_flags(args) {
        Ok(paths) => paths,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    #[cfg(windows)]
    {
        match win32_hook::run_watch(&ready, &stop, &log) {
            Ok(()) => EXIT_OK,
            Err(err) => {
                eprintln!("watch_error={err}");
                EXIT_FAILED
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (ready, stop, log);
        eprintln!("console_window_watch watch is only supported on Windows");
        EXIT_USAGE
    }
}

fn parse_watch_flags(args: &[String]) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let mut ready = None;
    let mut stop = None;
    let mut log = None;
    let mut index = 0usize;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--ready-file" => ready = Some(PathBuf::from(value)),
            "--stop-file" => stop = Some(PathBuf::from(value)),
            "--log-file" => log = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag: {other}")),
        }
        index += 2;
    }
    Ok((
        ready.ok_or_else(|| "missing --ready-file".to_string())?,
        stop.ok_or_else(|| "missing --stop-file".to_string())?,
        log.ok_or_else(|| "missing --log-file".to_string())?,
    ))
}

fn run_list_visible_cli(args: &[String]) -> u8 {
    if !args.is_empty() {
        eprintln!("usage: console_window_watch list-visible");
        return EXIT_USAGE;
    }
    #[cfg(windows)]
    {
        match win32_hook::list_visible_console_windows() {
            Ok(windows) => {
                for entry in windows {
                    println!("{}", entry.format_line());
                }
                EXIT_OK
            }
            Err(err) => {
                eprintln!("list_visible_error={err}");
                EXIT_FAILED
            }
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("console_window_watch list-visible is only supported on Windows");
        EXIT_USAGE
    }
}

fn run_flash_console_cli(args: &[String]) -> u8 {
    let hold_ms = match parse_hold_ms_flag(args) {
        Ok(ms) => ms,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    #[cfg(windows)]
    {
        match win32_hook::flash_console(hold_ms) {
            Ok(()) => {
                println!("flashed_console=true hold_ms={hold_ms}");
                EXIT_OK
            }
            Err(err) => {
                eprintln!("flash_error={err}");
                EXIT_FAILED
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hold_ms;
        eprintln!("console_window_watch flash-console is only supported on Windows");
        EXIT_USAGE
    }
}

fn run_flash_child_cli(args: &[String]) -> u8 {
    let [ms_arg] = args else {
        eprintln!("usage: console_window_watch flash-child <hold-ms>");
        return EXIT_USAGE;
    };
    let Ok(hold_ms) = ms_arg.parse::<u64>() else {
        eprintln!("invalid hold-ms: {ms_arg}");
        return EXIT_USAGE;
    };
    if hold_ms > 0 {
        thread::sleep(Duration::from_millis(hold_ms));
    }
    EXIT_OK
}

fn parse_hold_ms_flag(args: &[String]) -> Result<u64, String> {
    if args.is_empty() {
        return Ok(DEFAULT_FLASH_HOLD_MS);
    }
    let [flag, value] = args else {
        return Err("expected optional --hold-ms <ms>".to_string());
    };
    if flag != "--hold-ms" {
        return Err(format!("unknown flag: {flag}"));
    }
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid --hold-ms value: {value}"))
}

fn run_check_log_cli(args: &[String]) -> u8 {
    let (log_path, ignore_path) = match parse_check_log_flags(args) {
        Ok(pair) => pair,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    match evaluate_log_files(&log_path, ignore_path.as_deref()) {
        Ok(unexpected) => {
            println!("console_sightings={}", unexpected.len());
            for sighting in &unexpected {
                println!("{}", sighting.format_line());
            }
            if unexpected.is_empty() {
                EXIT_OK
            } else {
                EXIT_FAILED
            }
        }
        Err(err) => {
            eprintln!("check_log_error={err}");
            EXIT_FAILED
        }
    }
}

fn parse_check_log_flags(args: &[String]) -> Result<(PathBuf, Option<PathBuf>), String> {
    let mut log_file = None;
    let mut ignore_file = None;
    let mut index = 0usize;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--log-file" => log_file = Some(PathBuf::from(value)),
            "--ignore-handles-file" => ignore_file = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag: {other}")),
        }
        index += 2;
    }
    let log_file = log_file.ok_or_else(|| "missing --log-file".to_string())?;
    Ok((log_file, ignore_file))
}

fn evaluate_log_files(
    log_path: &Path,
    ignore_path: Option<&Path>,
) -> Result<Vec<model::ConsoleSighting>, String> {
    let log_text = fs::read_to_string(log_path)
        .map_err(|err| format!("could not read {}: {err}", log_path.display()))?;
    let sightings = parse_sightings_log(&log_text)?;
    let ignored = match ignore_path {
        Some(path) if path.is_file() => {
            let text = fs::read_to_string(path)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?;
            parse_handle_list(&text)?
        }
        _ => BTreeSet::new(),
    };
    Ok(filter_sightings(&sightings, &ignored))
}

fn run_verify_self_test_cli(args: &[String]) -> u8 {
    let (exit_code, stdout_path, stderr_path) = match parse_verify_self_test_flags(args) {
        Ok(tuple) => tuple,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let stdout = match fs::read_to_string(&stdout_path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("verify_self_test_error=could not read stdout file: {err}");
            return EXIT_FAILED;
        }
    };
    let stderr = match fs::read_to_string(&stderr_path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("verify_self_test_error=could not read stderr file: {err}");
            return EXIT_FAILED;
        }
    };
    match verify_self_test_result(exit_code, &stdout, &stderr) {
        Ok(verdict) => {
            println!(
                "console_watcher_self_test=PASS sightings={} first={}",
                verdict.sightings_count,
                verdict.first.format_line()
            );
            EXIT_OK
        }
        Err(reason) => {
            println!("console_watcher_self_test=FAIL reason={reason}");
            EXIT_FAILED
        }
    }
}

fn parse_verify_self_test_flags(args: &[String]) -> Result<(i32, PathBuf, PathBuf), String> {
    let mut exit_code = None;
    let mut stdout_file = None;
    let mut stderr_file = None;
    let mut index = 0usize;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--exit-code" => {
                exit_code = Some(
                    value
                        .parse::<i32>()
                        .map_err(|_| format!("invalid --exit-code: {value}"))?,
                );
            }
            "--stdout-file" => stdout_file = Some(PathBuf::from(value)),
            "--stderr-file" => stderr_file = Some(PathBuf::from(value)),
            other => return Err(format!("unknown flag: {other}")),
        }
        index += 2;
    }
    Ok((
        exit_code.ok_or_else(|| "missing --exit-code".to_string())?,
        stdout_file.ok_or_else(|| "missing --stdout-file".to_string())?,
        stderr_file.ok_or_else(|| "missing --stderr-file".to_string())?,
    ))
}
