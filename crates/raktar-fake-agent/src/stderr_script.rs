use std::io::Write;
use std::time::Duration;

use agent_client_protocol::{Error, Result};

use crate::options::ScriptOptions;
use crate::options_parse_values::parse_text_arg;

const DEFAULT_FAIL_EXIT_CODE: i32 = 1;
const DEFAULT_PAD_CHAR: char = 'z';
const STDERR_CHUNK_DELAY: Duration = Duration::from_millis(20);
const STDERR_WRITE_ERROR: &str = "stderr write failed";
const STDERR_FILE_ERROR: &str = "stderr file read failed";
const TOKEN_FLAG: &str = "--token";
const TOKEN_FLAG_PREFIX: &str = "--token=";
const TOKEN_COLON_PREFIX: &str = "--token:";
const PASSWORD_FLAG: &str = "--password";
const PASSWORD_FLAG_PREFIX: &str = "--password=";
const SECRET_COLON_PREFIX: &str = "--secret:";
const AUTH_TOKEN_FLAG: &str = "--auth:token";
const USE_TOKEN_FLAG: &str = "--use-token";

pub(crate) fn maybe_fail_on_start(options: &ScriptOptions, raw_args: &[String]) -> Result<()> {
    let code = exit_code(options);
    if options.fail_stderr_dump_env_args {
        write_env_and_args(raw_args).map_err(stderr_write_error)?;
        std::process::exit(code);
    }
    if let Some(path) = &options.fail_stderr_file {
        let text = std::fs::read_to_string(path).map_err(stderr_file_error)?;
        write_and_flush(&text).map_err(stderr_write_error)?;
        std::process::exit(code);
    }
    if let Some(name) = &options.fail_stderr_split_env {
        write_split_env(options, name).map_err(stderr_write_error)?;
        std::process::exit(code);
    }
    if !options.fail_stderr.is_empty() {
        write_fail_stderr(options).map_err(stderr_write_error)?;
        std::process::exit(code);
    }
    Ok(())
}

pub(crate) fn maybe_exit_with_stderr(options: &ScriptOptions, text: Option<&str>) -> Result<()> {
    let Some(text) = text else {
        return Ok(());
    };
    write_and_flush(text).map_err(stderr_write_error)?;
    std::process::exit(exit_code(options));
}

pub(crate) fn exit_code(options: &ScriptOptions) -> i32 {
    options.fail_exit_code.unwrap_or(DEFAULT_FAIL_EXIT_CODE)
}

pub(crate) fn split_at_char_midpoint(text: &str) -> (&str, &str) {
    let mid = text.chars().count() / 2;
    let split_byte = text
        .char_indices()
        .nth(mid)
        .map_or(text.len(), |(index, _)| index);
    text.split_at(split_byte)
}

fn pad_text(options: &ScriptOptions) -> String {
    let Some(count) = options.fail_stderr_pad_after else {
        return String::new();
    };
    let ch = options.fail_stderr_pad_char.unwrap_or(DEFAULT_PAD_CHAR);
    std::iter::repeat_n(ch, count).collect()
}

fn write_fail_stderr(options: &ScriptOptions) -> std::io::Result<()> {
    let last_index = options.fail_stderr.len().saturating_sub(1);
    let padding = pad_text(options);
    for (index, part) in options.fail_stderr.iter().enumerate() {
        if index > 0 {
            // Pause between parts so the host reads separate stderr chunks.
            std::thread::sleep(STDERR_CHUNK_DELAY);
        }
        if index == last_index && !padding.is_empty() {
            let combined = format!("{part}{padding}");
            write_and_flush(&combined)?;
        } else {
            write_and_flush(part)?;
        }
    }
    Ok(())
}

fn write_split_env(options: &ScriptOptions, name: &str) -> std::io::Result<()> {
    let value = std::env::var(name).unwrap_or_default();
    let (first, second) = split_at_char_midpoint(&value);
    write_and_flush(first)?;
    // Pause between halves so the host reads separate stderr chunks.
    std::thread::sleep(STDERR_CHUNK_DELAY);
    let tail = format!("{second}{}", pad_text(options));
    write_and_flush(&tail)
}

fn write_env_and_args(raw_args: &[String]) -> std::io::Result<()> {
    let vars = std::env::vars_os().map(|(key, value)| {
        (
            key.to_string_lossy().into_owned(),
            value.to_string_lossy().into_owned(),
        )
    });
    let output = format_dump_env_args(vars, raw_args);
    write_and_flush(&output)
}

fn format_dump_env_args(
    vars: impl IntoIterator<Item = (String, String)>,
    raw_args: &[String],
) -> String {
    let mut entries: Vec<(String, String)> = vars.into_iter().collect();
    // Put long host variables first so short test variables stay in the 4,096 tail.
    entries.sort_by(|left, right| {
        let left_len = left.0.len() + left.1.len();
        let right_len = right.0.len() + right.1.len();
        right_len.cmp(&left_len).then_with(|| left.0.cmp(&right.0))
    });
    let mut output = String::new();
    for (key, value) in entries {
        output.push_str(&key);
        output.push('=');
        output.push_str(&value);
        output.push('\n');
    }
    for arg in raw_args {
        output.push_str("ARG=");
        output.push_str(arg);
        output.push('\n');
    }
    output.push_str("ARGS=");
    output.push_str(&raw_args.join(" "));
    output.push('\n');
    output
}

fn write_and_flush(text: &str) -> std::io::Result<()> {
    let mut stderr = std::io::stderr().lock();
    stderr.write_all(text.as_bytes())?;
    stderr.flush()
}

pub(crate) fn apply_secret_passthrough_flag(
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> std::result::Result<bool, String> {
    match arg {
        TOKEN_FLAG => {
            parse_text_arg(TOKEN_FLAG, args.next())?;
        }
        PASSWORD_FLAG => {
            parse_text_arg(PASSWORD_FLAG, args.next())?;
        }
        AUTH_TOKEN_FLAG => {
            parse_text_arg(AUTH_TOKEN_FLAG, args.next())?;
        }
        USE_TOKEN_FLAG => {}
        _ if arg.starts_with(TOKEN_FLAG_PREFIX) => {
            ignore_prefixed_text_arg(arg, TOKEN_FLAG_PREFIX)?;
        }
        _ if arg.starts_with(TOKEN_COLON_PREFIX) => {
            ignore_prefixed_text_arg(arg, TOKEN_COLON_PREFIX)?;
        }
        _ if arg.starts_with(PASSWORD_FLAG_PREFIX) => {
            ignore_prefixed_text_arg(arg, PASSWORD_FLAG_PREFIX)?;
        }
        _ if arg.starts_with(SECRET_COLON_PREFIX) => {
            ignore_prefixed_text_arg(arg, SECRET_COLON_PREFIX)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn ignore_prefixed_text_arg(arg: &str, prefix: &str) -> std::result::Result<(), String> {
    let Some(value) = arg.strip_prefix(prefix) else {
        return Err(format!("unknown argument: {arg}"));
    };
    if value.is_empty() {
        return Err(format!("empty value for {prefix}"));
    }
    Ok(())
}

fn stderr_write_error(error: std::io::Error) -> Error {
    Error::invalid_params().data(format!("{STDERR_WRITE_ERROR}: {error}"))
}

fn stderr_file_error(error: std::io::Error) -> Error {
    Error::invalid_params().data(format!("{STDERR_FILE_ERROR}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{
        apply_secret_passthrough_flag, exit_code, format_dump_env_args, pad_text,
        split_at_char_midpoint,
    };
    use crate::options::ScriptOptions;

    #[test]
    fn splits_ascii_strings_at_midpoint() {
        assert_eq!(split_at_char_midpoint(""), ("", ""));
        assert_eq!(split_at_char_midpoint("a"), ("", "a"));
        assert_eq!(split_at_char_midpoint("abcd"), ("ab", "cd"));
        assert_eq!(split_at_char_midpoint("abcde"), ("ab", "cde"));
    }

    #[test]
    fn splits_unicode_strings_on_char_boundaries() {
        let odd = "é€😀";
        let (first, second) = split_at_char_midpoint(odd);
        assert_eq!((first, second), ("é", "€😀"));
        assert_eq!(format!("{first}{second}"), odd);

        let even = "é€😀x";
        let (first, second) = split_at_char_midpoint(even);
        assert_eq!((first, second), ("é€", "😀x"));
        assert_eq!(format!("{first}{second}"), even);
    }

    #[test]
    fn builds_default_and_custom_padding() {
        let mut options = ScriptOptions::default();
        assert_eq!(pad_text(&options), "");

        options.fail_stderr_pad_after = Some(3);
        assert_eq!(pad_text(&options), "zzz");

        options.fail_stderr_pad_char = Some('é');
        assert_eq!(pad_text(&options), "ééé");
    }

    #[test]
    fn resolves_default_and_custom_exit_code() {
        let mut options = ScriptOptions::default();
        assert_eq!(exit_code(&options), 1);

        options.fail_exit_code = Some(42);
        assert_eq!(exit_code(&options), 42);
    }

    #[test]
    fn formats_env_and_args_dump() {
        let vars = vec![("TEST_KEY".to_owned(), "test-value".to_owned())];
        let args = vec!["--flag".to_owned(), "value".to_owned()];
        let dump = format_dump_env_args(vars, &args);
        assert_eq!(
            dump,
            "TEST_KEY=test-value\nARG=--flag\nARG=value\nARGS=--flag value\n"
        );
    }

    #[test]
    fn accepts_and_validates_secret_passthrough_flags() {
        let mut args = vec![
            "--token:YWJj=".to_owned(),
            "--token:YWJjZA==".to_owned(),
            "--secret:abc=def".to_owned(),
            "--auth:token".to_owned(),
            "COMPOUND_SECRET".to_owned(),
            "--use-token".to_owned(),
            "--password".to_owned(),
            "REAL_PW".to_owned(),
        ]
        .into_iter();
        while let Some(arg) = args.next() {
            assert_eq!(apply_secret_passthrough_flag(&arg, &mut args), Ok(true));
        }

        let mut empty = std::iter::empty::<String>();
        assert_eq!(
            apply_secret_passthrough_flag("--unrelated", &mut empty),
            Ok(false)
        );
        assert!(apply_secret_passthrough_flag("--token:", &mut empty).is_err());
        assert!(apply_secret_passthrough_flag("--secret:", &mut empty).is_err());
        assert!(apply_secret_passthrough_flag("--auth:token", &mut empty).is_err());
    }
}
