use crate::options::ScriptOptions;
use crate::options_parse_values::{parse_millis_for_flag, parse_text_arg};

const INITIALIZE_VERSION_2_FLAG: &str = "--initialize-version-2";
const NEW_SESSION_PID_LOG_FLAG: &str = "--new-session-pid-log";
const DISCONNECT_MARKER_FLAG: &str = "--disconnect-marker";
const NEW_SESSION_DELAY_FLAG: &str = "--new-session-delay-ms";

pub(crate) fn apply_extra_flag(
    options: &mut ScriptOptions,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        INITIALIZE_VERSION_2_FLAG => options.initialize_version_2 = true,
        NEW_SESSION_PID_LOG_FLAG => {
            options.new_session_pid_log =
                Some(parse_text_arg(NEW_SESSION_PID_LOG_FLAG, args.next())?);
        }
        DISCONNECT_MARKER_FLAG => {
            options.disconnect_marker = Some(parse_text_arg(DISCONNECT_MARKER_FLAG, args.next())?);
        }
        NEW_SESSION_DELAY_FLAG => {
            options.new_session_delay =
                Some(parse_millis_for_flag(NEW_SESSION_DELAY_FLAG, args.next())?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
