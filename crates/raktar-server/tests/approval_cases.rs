mod approval_cases_support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use approval_cases_support::{CaseFile, CaseOutcome, run_case};

const CASE_FILE: &str = "../../docs/specs/cases/approval-cases.json";
const CASE_TIMEOUT: Duration = Duration::from_secs(15);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B188 to B202: every case in the shared table passes through the driver and the rule.
async fn approval_cases_match_the_rules() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(CASE_FILE);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("cannot read approval case file {}: {error}", path.display())
    });
    let file: CaseFile = serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!(
            "cannot parse approval case file {}: {error}",
            path.display()
        )
    });
    assert_eq!(file.form, 1, "approval cases form");
    let mut failures = Vec::new();
    let mut ran = 0_usize;
    for case in &file.cases {
        let name = case.name.clone();
        let rules = case.rules.clone();
        let result = tokio::time::timeout(CASE_TIMEOUT, run_case(case)).await;
        match result {
            Ok(Ok(CaseOutcome::Ran)) => ran += 1,
            Ok(Ok(CaseOutcome::Skipped)) => {}
            Ok(Err(error)) => failures.push(format!("case {name:?} rules {rules:?}: {error}")),
            Err(_) => failures.push(format!("case {name:?} rules {rules:?}: timed out")),
        }
    }
    assert!(ran > 0, "no approval case ran");
    assert!(
        failures.is_empty(),
        "approval cases failed:\n{}",
        failures.join("\n")
    );
}
