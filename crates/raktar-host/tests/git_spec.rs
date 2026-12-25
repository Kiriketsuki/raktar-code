mod git_spec_support;
mod git_support;

use std::future::Future;
use std::panic::AssertUnwindSafe;

fn main() {
    if let Some(code) = git_spec_support::try_run_mode() {
        std::process::exit(code);
    }
    let filter = test_filter();
    let runtime = test_runtime();
    if run_all(&runtime, filter.as_deref()) {
        std::process::exit(1);
    }
}

fn run_one<F: Future<Output = ()>>(
    runtime: &tokio::runtime::Runtime,
    filter: Option<&str>,
    name: &str,
    future: F,
) -> bool {
    if filter.is_some_and(|wanted| wanted != name) {
        return false;
    }
    println!("test {name} ...");
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| runtime.block_on(future)));
    if result.is_err() {
        println!("FAILED {name}");
        return true;
    }
    false
}

fn run_all(runtime: &tokio::runtime::Runtime, filter: Option<&str>) -> bool {
    let mut failed = false;
    failed |= run_one(
        runtime,
        filter,
        "a11_repository_state_bounds",
        git_spec_support::limits::a11_repository_state_bounds(),
    );
    failed |= run_one(
        runtime,
        filter,
        "a12_file_diff_bounds_and_sizes",
        git_spec_support::limits::a12_file_diff_bounds_and_sizes(),
    );
    failed |= run_one(
        runtime,
        filter,
        "a13_time_limits_and_overflow_ends",
        git_spec_support::limits::a13_time_limits_and_overflow_ends(),
    );
    failed |= run_one(
        runtime,
        filter,
        "task_476_19_a13_01_02_default_timeout_and_skipped_queries",
        git_spec_support::limits::task_476_19_a13_01_02_default_timeout_and_skipped_queries(),
    );
    failed |= run_one(
        runtime,
        filter,
        "a14_reads_avoid_user_programs_and_inherited_repository",
        git_spec_support::settings::a14_reads_avoid_user_programs_and_inherited_repository(),
    );
    failed |= run_one(
        runtime,
        filter,
        "a15_git_settings_and_untracked_modes",
        git_spec_support::settings::a15_git_settings_and_untracked_modes(),
    );
    failed |= run_one(
        runtime,
        filter,
        "a16_literal_paths_and_folder",
        git_spec_support::settings::a16_literal_paths_and_folder(),
    );
    failed
}

fn test_filter() -> Option<String> {
    std::env::args().find_map(|argument| argument.strip_prefix("--run-test=").map(str::to_string))
}

fn test_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
}
