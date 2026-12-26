use crate::options::ScriptOptions;
use crate::options_parse_values::parse_text_arg;

const INITIALIZE_VERSION_2_FLAG: &str = "--initialize-version-2";
const NEW_SESSION_PID_LOG_FLAG: &str = "--new-session-pid-log";
const DISCONNECT_MARKER_FLAG: &str = "--disconnect-marker";
const HANDSHAKE_ARRIVED_FLAG: &str = "--handshake-arrived";
const SESSION_CALL_ARRIVED_FLAG: &str = "--session-call-arrived";
const SESSION_CALL_WAIT_FOR_FLAG: &str = "--session-call-wait-for";
const SET_MODE_ARRIVED_FLAG: &str = "--set-mode-arrived";
const PROMPT_ARRIVED_FLAG: &str = "--prompt-arrived";
const FORK_SESSION_FLAG: &str = "--fork-session";
const RAW_PERMISSION_TOOL_CALL_FILE_FLAG: &str = "--raw-permission-tool-call-file";

pub(crate) fn apply_extra_flag(
    options: &mut ScriptOptions,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        INITIALIZE_VERSION_2_FLAG => options.initialize_version_2 = true,
        FORK_SESSION_FLAG => options.fork_session = true,
        NEW_SESSION_PID_LOG_FLAG => {
            options.new_session_pid_log =
                Some(parse_text_arg(NEW_SESSION_PID_LOG_FLAG, args.next())?);
        }
        DISCONNECT_MARKER_FLAG => {
            options.disconnect_marker = Some(parse_text_arg(DISCONNECT_MARKER_FLAG, args.next())?);
        }
        RAW_PERMISSION_TOOL_CALL_FILE_FLAG => {
            options.raw_permission_tool_call_file = Some(parse_text_arg(
                RAW_PERMISSION_TOOL_CALL_FILE_FLAG,
                args.next(),
            )?);
        }
        _ => return apply_gate_flag(options, arg, args),
    }
    Ok(true)
}

fn apply_gate_flag(
    options: &mut ScriptOptions,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match arg {
        HANDSHAKE_ARRIVED_FLAG => {
            options.handshake_arrived = Some(parse_text_arg(HANDSHAKE_ARRIVED_FLAG, args.next())?);
        }
        SESSION_CALL_ARRIVED_FLAG => {
            options.session_call_arrived =
                Some(parse_text_arg(SESSION_CALL_ARRIVED_FLAG, args.next())?);
        }
        SESSION_CALL_WAIT_FOR_FLAG => {
            options.session_call_wait_for =
                Some(parse_text_arg(SESSION_CALL_WAIT_FOR_FLAG, args.next())?);
        }
        SET_MODE_ARRIVED_FLAG => {
            options.set_mode_arrived = Some(parse_text_arg(SET_MODE_ARRIVED_FLAG, args.next())?);
        }
        PROMPT_ARRIVED_FLAG => {
            options.prompt_arrived = Some(parse_text_arg(PROMPT_ARRIVED_FLAG, args.next())?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}
