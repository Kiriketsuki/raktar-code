use crate::options::ScriptOptions;
use crate::options_parse_values::{parse_count_arg, parse_i32_arg, parse_text_arg};

const FAIL_STDERR_FLAG: &str = "--fail-stderr";
const FAIL_STDERR_FILE_FLAG: &str = "--fail-stderr-file";
const FAIL_EXIT_CODE_FLAG: &str = "--fail-exit-code";
const STDERR_FLOOD_BYTES_FLAG: &str = "--stderr-flood-bytes";
const STDERR_ON_PROMPT_FILE_FLAG: &str = "--stderr-on-prompt-file";
const STDERR_ON_LOAD_FILE_FLAG: &str = "--stderr-on-load-file";

pub(crate) fn apply_stderr_flag(
    options: &mut ScriptOptions,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        FAIL_STDERR_FLAG => {
            options
                .fail_stderr
                .push(parse_text_arg(FAIL_STDERR_FLAG, args.next())?);
        }
        FAIL_STDERR_FILE_FLAG => {
            options.fail_stderr_file = Some(parse_text_arg(FAIL_STDERR_FILE_FLAG, args.next())?);
        }
        FAIL_EXIT_CODE_FLAG => {
            options.fail_exit_code = Some(parse_i32_arg(FAIL_EXIT_CODE_FLAG, args.next())?);
        }
        _ => return apply_stderr_target_flag(options, arg, args),
    }
    Ok(true)
}

fn apply_stderr_target_flag(
    options: &mut ScriptOptions,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        STDERR_FLOOD_BYTES_FLAG => {
            options.stderr_flood_bytes =
                Some(parse_count_arg(STDERR_FLOOD_BYTES_FLAG, args.next())?);
        }
        STDERR_ON_PROMPT_FILE_FLAG => {
            options.stderr_on_prompt_file =
                Some(parse_text_arg(STDERR_ON_PROMPT_FILE_FLAG, args.next())?);
        }
        STDERR_ON_LOAD_FILE_FLAG => {
            options.stderr_on_load_file =
                Some(parse_text_arg(STDERR_ON_LOAD_FILE_FLAG, args.next())?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
