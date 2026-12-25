//! Linux desktop walk and HiDPI scale proof program for issue #704 step 2 part B.

#[path = "../window_picture_check/checks.rs"]
#[allow(dead_code)]
mod checks;
#[path = "../window_picture_check/image.rs"]
#[allow(dead_code)]
mod image;
#[path = "../window_picture_check/window_checks.rs"]
#[allow(dead_code)]
mod window_checks;

mod backend;
mod picture_checks;
mod rkm_parse;
mod store_probe;
#[cfg(test)]
mod tests;
mod walk_lifecycle;
mod walk_open_points;
mod walk_scale;
mod walk_steps;

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::backend::{BackendConfig, BackendKind, DisplayBackend};
use crate::image::RgbImage;
use crate::walk_scale::{ScaleConfig, run_scale_check};
use crate::walk_steps::{WalkConfig, run_walk};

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
    out_dir: Option<PathBuf>,
    work_dir: Option<PathBuf>,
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
        match key {
            "--backend" => flags.backend = Some(BackendKind::parse(val)?),
            "--scale-percent" => {
                flags.scale_percent = Some(
                    val.parse::<u32>()
                        .map_err(|_| format!("invalid scale-percent '{val}'"))?,
                )
            }
            "--app-bin" => flags.app_bin = Some(PathBuf::from(val)),
            "--server-bin" => flags.server_bin = Some(PathBuf::from(val)),
            "--fake-agent-bin" => flags.fake_agent_bin = Some(PathBuf::from(val)),
            "--out-dir" => flags.out_dir = Some(PathBuf::from(val)),
            "--work-dir" => flags.work_dir = Some(PathBuf::from(val)),
            "--display" => flags.display = Some(val.clone()),
            "--wayland-display" => flags.wayland_display = Some(val.clone()),
            "--sway-sock" => flags.sway_sock = Some(val.clone()),
            "--runtime-dir" => flags.runtime_dir = Some(PathBuf::from(val)),
            "--summary-file" => flags.summary_file = Some(PathBuf::from(val)),
            "--failures-file" => flags.failures_file = Some(PathBuf::from(val)),
            other => return Err(format!("unknown flag '{other}'")),
        }
        idx += 2;
    }
    Ok(flags)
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
        flags.app_bin,
        flags.server_bin,
        flags.fake_agent_bin,
        flags.out_dir,
        flags.work_dir,
    )
    else {
        eprintln!("missing required walk arguments");
        return EXIT_USAGE;
    };
    let backend = DisplayBackend::new(BackendConfig {
        kind,
        display: flags.display,
        wayland_display: flags.wayland_display,
        sway_sock: flags.sway_sock,
        runtime_dir: flags.runtime_dir,
    });
    let report = run_walk(&WalkConfig {
        backend,
        app_bin,
        server_bin,
        fake_agent_bin,
        out_dir,
        work_dir,
    });
    emit_lines(&report.summary, flags.summary_file.as_deref());
    emit_lines(&report.failures, flags.failures_file.as_deref());
    if report.failures.is_empty() {
        EXIT_OK
    } else {
        EXIT_FAILED
    }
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
        flags.app_bin,
        flags.server_bin,
        flags.out_dir,
        flags.work_dir,
    )
    else {
        eprintln!("missing required scale arguments");
        return EXIT_USAGE;
    };
    let backend = DisplayBackend::new(BackendConfig {
        kind,
        display: flags.display,
        wayland_display: flags.wayland_display,
        sway_sock: flags.sway_sock,
        runtime_dir: flags.runtime_dir,
    });
    let outcome = run_scale_check(&ScaleConfig {
        backend,
        app_bin,
        server_bin,
        out_dir,
        work_dir,
        scale_percent,
    });
    emit_lines(&outcome.summary, flags.summary_file.as_deref());
    emit_lines(&outcome.failures, flags.failures_file.as_deref());
    if outcome.failures.is_empty() {
        EXIT_OK
    } else {
        EXIT_FAILED
    }
}

fn emit_lines(lines: &[String], file_path: Option<&Path>) {
    for line in lines {
        println!("{line}");
    }
    if let Some(path) = file_path
        && !lines.is_empty()
    {
        let mut text = fs::read_to_string(path).unwrap_or_default();
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        let _ = fs::write(path, text);
    }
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
