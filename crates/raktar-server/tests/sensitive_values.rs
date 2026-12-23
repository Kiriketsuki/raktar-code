mod common;
mod ready_check_support;
#[path = "sensitive_values/support.rs"]
mod support;

#[path = "sensitive_values/hard_stop.rs"]
mod hard_stop;
#[path = "sensitive_values/migration_and_agent.rs"]
mod migration_and_agent;
#[path = "sensitive_values/records.rs"]
mod records;
#[path = "sensitive_values/save_rules.rs"]
mod save_rules;

use std::fs;
use std::path::Path;

pub(crate) const HELPER_TEST: &str = "helper_agent_reports_environment_digest";
pub(crate) const TARGET_ENV: &str = "RAKTAR_TEST_SECRET";
pub(crate) const REPORT_ENV: &str = "RAKTAR_TEST_AGENT_REPORT";
pub(crate) const TARGET_NAME_ENV: &str = "RAKTAR_TEST_TARGET_NAME";
const BASE_SECONDS: i64 = 1_798_761_600;
pub(crate) const SUBSCRIPTION_ID: &str = "env-sub";
const FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const WARNING_EVENT: &str = "sensitive_value_migration_unreadable";

/// Helper executable path: this same test binary runs only this ignored test.
///
/// Spec 15 A53, A54 and A55 use an agent that reports what environment it gets.
#[test]
#[ignore]
fn helper_agent_reports_environment_digest() {
    let Ok(report) = std::env::var(REPORT_ENV) else {
        return;
    };
    let target_name = std::env::var(TARGET_NAME_ENV).unwrap_or_else(|_| TARGET_ENV.to_string());
    let value = std::env::var(target_name).unwrap_or_default();
    if let Some(parent) = Path::new(&report).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(report, support::digest_hex(value.as_bytes())).expect("write agent report");
}
