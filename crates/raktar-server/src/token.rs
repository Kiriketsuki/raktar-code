use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// Length of one startup token window in seconds, twelve hours.
pub const STARTUP_WINDOW_SECONDS: u64 = 12 * 60 * 60;
const TOKEN_BYTES: usize = 32;
const TOKEN_HEX_LENGTH: usize = TOKEN_BYTES * 2;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    KeyRejected,
}

/// Derive the startup token for one window number under the startup secret.
pub fn derive_startup_token(secret: &str, window_number: u64) -> Result<String, TokenError> {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| TokenError::KeyRejected)?;
    mac.update(window_number.to_string().as_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut token = String::with_capacity(TOKEN_HEX_LENGTH);
    for byte in bytes {
        token.push_str(&format!("{byte:02x}"));
    }
    Ok(token)
}

/// Accept a token only for the current window or one adjacent window.
pub fn verify_startup_token(secret: &str, token: &str, window_number: u64) -> bool {
    verify_window(secret, token, window_number)
        || window_number
            .checked_sub(1)
            .is_some_and(|previous| verify_window(secret, token, previous))
        || window_number
            .checked_add(1)
            .is_some_and(|next| verify_window(secret, token, next))
}

fn verify_window(secret: &str, token: &str, window_number: u64) -> bool {
    let Some(expected) = decode_token(token) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(window_number.to_string().as_bytes());
    mac.verify_slice(&expected).is_ok()
}

fn decode_token(token: &str) -> Option<Vec<u8>> {
    let bytes = token.as_bytes();
    if bytes.len() != TOKEN_HEX_LENGTH {
        return None;
    }
    let mut decoded = Vec::with_capacity(TOKEN_BYTES);
    let (pairs, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    for pair in pairs {
        let high = hex_value(*pair.first()?)?;
        let low = hex_value(*pair.get(1)?)?;
        decoded.push((high << 4) | low);
    }
    Some(decoded)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn is_valid_token_shape(token: &str) -> bool {
    token.len() == TOKEN_HEX_LENGTH && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}
