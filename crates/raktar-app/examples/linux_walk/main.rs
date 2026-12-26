//! Linux desktop walk and HiDPI scale proof program for issue #704 step 2 part B.

#[path = "../window_picture_check/checks_shared.rs"]
mod checks;
#[path = "../window_picture_check/image.rs"]
mod image;
#[path = "../window_picture_check/walk_shared.rs"]
mod window_checks;

mod backend;
mod backend_proc;
mod font_checks;
mod picture_checks;
mod rkm_parse;
mod store_probe;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extra;
mod walk_lifecycle;
mod walk_open_points;
mod walk_quiet_wait;
mod walk_scale;
mod walk_second_start;
mod walk_steps;
mod walk_sway;
mod walk_token_leak;

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::backend::{BackendConfig, BackendKind, DisplayBackend};
use crate::image::RgbImage;
use crate::walk_quiet_wait::run_quiet_wait_walk;
use crate::walk_scale::{ScaleConfig, run_scale_check};
use crate::walk_steps::{WalkConfig, run_walk};
use crate::walk_sway::{SwaySecondStartConfig, run_sway_second_start};
use crate::walk_token_leak::{TokenLeakConfig, run_token_leak_check};

const EXIT_OK: u8 = 0;
const EXIT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(run_cli(&args))
}

fn run_cli(args: &[String]) -> u8 {
    let Some((sub, rest)) = args.split_first() else {
        print_usage();
        return EXIT_USAGE;
    };
    match sub.as_str() {
        "walk" => run_walk_cli(rest),
        "scale" => run_scale_cli(rest),
        "quiet-wait" => run_quiet_wait_cli(rest),
        "sway-second-start" => run_sway_second_start_cli(rest),
        "check-token-leak" => run_token_leak_cli(rest),
        other => {
            eprintln!("unknown subcommand: {other}");
            print_usage();
            EXIT_USAGE
        }
    }
}

fn print_usage() {
    eprintln!(
        "usage: linux_walk walk --backend <x11|wayland> --app-bin <p> --server-bin <p> --fake-agent-bin <p> --out-dir <d> --work-dir <d> [--display :99 | --wayland-display w --sway-sock s --runtime-dir d]"
    );
    eprintln!(
        "       linux_walk scale --backend <x11|wayland> --scale-percent <125|150|200> --app-bin <p> --server-bin <p> --out-dir <d> --work-dir <d> [--display :97 | --wayland-display w --sway-sock s --runtime-dir d]"
    );
}

#[derive(Default)]
struct CliFlags {
    backend: Option<BackendKind>,
    scale_percent: Option<u32>,
    app_bin: Option<PathBuf>,
    server_bin: Option<PathBuf>,
    fake_agent_bin: Option<PathBuf>,
    check_views_bin: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    work_dir: Option<PathBuf>,
    token_dir: Option<PathBuf>,
    scan_dir: Option<PathBuf>,
    display: Option<String>,
    wayland_display: Option<String>,
    sway_sock: Option<String>,
    runtime_dir: Option<PathBuf>,
    summary_file: Option<PathBuf>,
    failures_file: Option<PathBuf>,
}

fn parse_flags(args: &[String]) -> Result<CliFlags, String> {
    let mut flags = CliFlags::default();
    let mut idx = 0usize;
    while idx < args.len() {
        let Some(key_str) = args.get(idx) else {
            break;
        };
        let key = key_str.as_str();
        let val = args
            .get(idx + 1)
            .ok_or_else(|| format!("missing value for {key}"))?;
        apply_flag(&mut flags, key, val)?;
        idx += 2;
    }
    Ok(flags)
}

fn apply_flag(flags: &mut CliFlags, key: &str, val: &str) -> Result<(), String> {
    match key {
        "--backend" => flags.backend = Some(BackendKind::parse(val)?),
        "--scale-percent" => {
            flags.scale_percent = Some(
                val.parse::<u32>()
                    .map_err(|_| format!("invalid scale-percent '{val}'"))?,
            );
        }
        "--app-bin" => flags.app_bin = Some(PathBuf::from(val)),
        "--server-bin" => flags.server_bin = Some(PathBuf::from(val)),
        "--fake-agent-bin" => flags.fake_agent_bin = Some(PathBuf::from(val)),
        "--check-views-bin" => flags.check_views_bin = Some(PathBuf::from(val)),
        "--out-dir" => flags.out_dir = Some(PathBuf::from(val)),
        "--work-dir" => flags.work_dir = Some(PathBuf::from(val)),
        "--token-dir" => flags.token_dir = Some(PathBuf::from(val)),
        "--scan-dir" => flags.scan_dir = Some(PathBuf::from(val)),
        "--display" => flags.display = Some(val.to_string()),
        "--wayland-display" => flags.wayland_display = Some(val.to_string()),
        "--sway-sock" => flags.sway_sock = Some(val.to_string()),
        "--runtime-dir" => flags.runtime_dir = Some(PathBuf::from(val)),
        "--summary-file" => flags.summary_file = Some(PathBuf::from(val)),
        "--failures-file" => flags.failures_file = Some(PathBuf::from(val)),
        other => return Err(format!("unknown flag '{other}'")),
    }
    Ok(())
}

fn backend_from_flags(kind: BackendKind, flags: &CliFlags) -> DisplayBackend {
    DisplayBackend::new(BackendConfig {
        kind,
        display: flags.display.clone(),
        wayland_display: flags.wayland_display.clone(),
        sway_sock: flags.sway_sock.clone(),
        runtime_dir: flags.runtime_dir.clone(),
    })
}

fn run_walk_cli(args: &[String]) -> u8 {
    let flags = match parse_flags(args) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let (
        Some(kind),
        Some(app_bin),
        Some(server_bin),
        Some(fake_agent_bin),
        Some(out_dir),
        Some(work_dir),
    ) = (
        flags.backend,
        flags.app_bin.clone(),
        flags.server_bin.clone(),
        flags.fake_agent_bin.clone(),
        flags.out_dir.clone(),
        flags.work_dir.clone(),
    )
    else {
        eprintln!("missing required walk arguments");
        return EXIT_USAGE;
    };
    let report = run_walk(&WalkConfig {
        backend: backend_from_flags(kind, &flags),
        app_bin,
        server_bin,
        fake_agent_bin,
        out_dir,
        work_dir,
    });
    finalize_cli_output(
        &report.summary,
        &report.failures,
        flags.summary_file.as_deref(),
        flags.failures_file.as_deref(),
    )
}

fn run_scale_cli(args: &[String]) -> u8 {
    let flags = match parse_flags(args) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let (
        Some(kind),
        Some(scale_percent),
        Some(app_bin),
        Some(server_bin),
        Some(out_dir),
        Some(work_dir),
    ) = (
        flags.backend,
        flags.scale_percent,
        flags.app_bin.clone(),
        flags.server_bin.clone(),
        flags.out_dir.clone(),
        flags.work_dir.clone(),
    )
    else {
        eprintln!("missing required scale arguments");
        return EXIT_USAGE;
    };
    let outcome = run_scale_check(&ScaleConfig {
        backend: backend_from_flags(kind, &flags),
        app_bin,
        server_bin,
        out_dir,
        work_dir,
        scale_percent,
    });
    finalize_cli_output(
        &outcome.summary,
        &outcome.failures,
        flags.summary_file.as_deref(),
        flags.failures_file.as_deref(),
    )
}

fn run_quiet_wait_cli(args: &[String]) -> u8 {
    let flags = match parse_flags(args) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let (
        Some(kind),
        Some(app_bin),
        Some(server_bin),
        Some(fake_agent_bin),
        Some(check_views_bin),
        Some(out_dir),
        Some(work_dir),
    ) = (
        flags.backend,
        flags.app_bin.clone(),
        flags.server_bin.clone(),
        flags.fake_agent_bin.clone(),
        flags.check_views_bin.clone(),
        flags.out_dir.clone(),
        flags.work_dir.clone(),
    )
    else {
        eprintln!("missing required quiet-wait arguments");
        return EXIT_USAGE;
    };
    let report = run_quiet_wait_walk(
        &WalkConfig {
            backend: backend_from_flags(kind, &flags),
            app_bin,
            server_bin,
            fake_agent_bin,
            out_dir,
            work_dir,
        },
        &check_views_bin,
    );
    finalize_cli_output(
        &report.summary,
        &report.failures,
        flags.summary_file.as_deref(),
        flags.failures_file.as_deref(),
    )
}

fn run_sway_second_start_cli(args: &[String]) -> u8 {
    let flags = match parse_flags(args) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let (Some(app_bin), Some(server_bin), Some(out_dir), Some(work_dir)) = (
        flags.app_bin.clone(),
        flags.server_bin.clone(),
        flags.out_dir.clone(),
        flags.work_dir.clone(),
    ) else {
        eprintln!("missing required sway-second-start arguments");
        return EXIT_USAGE;
    };
    let report = run_sway_second_start(&SwaySecondStartConfig {
        backend: backend_from_flags(BackendKind::Wayland, &flags),
        app_bin,
        server_bin,
        out_dir,
        work_dir,
    });
    finalize_cli_output(
        &report.summary,
        &report.failures,
        flags.summary_file.as_deref(),
        flags.failures_file.as_deref(),
    )
}

fn run_token_leak_cli(args: &[String]) -> u8 {
    let flags = match parse_flags(args) {
        Ok(f) => f,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE;
        }
    };
    let (Some(token_dir), Some(scan_dir), Some(work_dir)) = (
        flags.token_dir.clone(),
        flags.scan_dir.clone(),
        flags.work_dir.clone(),
    ) else {
        eprintln!("missing required check-token-leak arguments");
        return EXIT_USAGE;
    };
    let report = run_token_leak_check(&TokenLeakConfig {
        token_dir,
        scan_dir,
        work_dir,
    });
    finalize_cli_output(
        &report.summary,
        &report.failures,
        flags.summary_file.as_deref(),
        flags.failures_file.as_deref(),
    )
}

fn finalize_cli_output(
    summary: &[String],
    failures: &[String],
    summary_file: Option<&Path>,
    failures_file: Option<&Path>,
) -> u8 {
    let mut write_failed = false;
    if let Err(msg) = emit_lines(summary, summary_file) {
        eprintln!("failed to write summary file: {msg}");
        write_failed = true;
    }
    if let Err(msg) = emit_lines(failures, failures_file) {
        eprintln!("failed to write failures file: {msg}");
        write_failed = true;
    }
    if failures.is_empty() && !write_failed {
        EXIT_OK
    } else {
        EXIT_FAILED
    }
}

pub(crate) fn emit_lines(lines: &[String], file_path: Option<&Path>) -> Result<(), String> {
    for line in lines {
        println!("{line}");
    }
    let Some(path) = file_path else {
        return Ok(());
    };
    if lines.is_empty() {
        return Ok(());
    }
    let mut text = if path.exists() {
        fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?
    } else {
        String::new()
    };
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

pub(crate) fn load_png(path: &Path) -> Result<RgbImage, String> {
    let meta =
        fs::metadata(path).map_err(|e| format!("missing picture {}: {e}", path.display()))?;
    if meta.len() == 0 {
        return Err(format!("empty picture: {}", path.display()));
    }
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("read PNG header: {e}"))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG buffer size overflow".to_string())?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode PNG frame: {e}"))?;
    let bytes = buf
        .get(..info.buffer_size())
        .ok_or_else(|| "PNG buffer slice overflow".to_string())?;
    match info.color_type {
        png::ColorType::Rgb => {
            RgbImage::from_rgb(info.width, info.height, bytes.to_vec()).map_err(|e| e.to_string())
        }
        png::ColorType::Rgba => {
            RgbImage::from_rgba(info.width, info.height, bytes).map_err(|e| e.to_string())
        }
        other => Err(format!("unsupported PNG color type {other:?}")),
    }
}
