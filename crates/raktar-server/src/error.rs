/// Exit code for a startup failure that is not a refusal.
pub const EXIT_STARTUP_FAILURE: u8 = 1;
/// Exit code for a startup refusal when another live server owns the state home.
pub const EXIT_OWNED_STATE_HOME: u8 = 10;
/// Exit code for a startup refusal when the state database is incompatible.
pub const EXIT_INCOMPATIBLE_DATABASE: u8 = 11;
/// Exit code for a server forced to end after the stop limit.
pub const EXIT_FORCED_STOP: u8 = 1;
