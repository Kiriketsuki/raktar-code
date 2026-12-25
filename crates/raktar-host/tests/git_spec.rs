mod git_spec_support;
mod git_support;

use std::panic::AssertUnwindSafe;

fn main() {
    if let Some(code) = git_spec_support::try_run_mode() {
        std::process::exit(code);
    }
    let filter = test_filter();
    let runtime = test_runtime();
    let mut failed = false;
    macro_rules! run {
        ($name:literal, $test:path) => {
            if filter.as_deref().map_or(true, |wanted| wanted == $name) {
                println!("test {} ...", $name);
                let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                    runtime.block_on($test());
                }));
                if result.is_err() {
                    println!("FAILED {}", $name);
                    failed = true;
                }
            }
        };
    }
    run!(
        "a11_repository_state_bounds",
        git_spec_support::limits::a11_repository_state_bounds
    );
    run!(
        "a12_file_diff_bounds_and_sizes",
        git_spec_support::limits::a12_file_diff_bounds_and_sizes
    );
    run!(
        "a13_time_limits_and_overflow_ends",
        git_spec_support::limits::a13_time_limits_and_overflow_ends
    );
    run!(
        "task_476_19_a13_01_02_default_timeout_and_skipped_queries",
        git_spec_support::limits::task_476_19_a13_01_02_default_timeout_and_skipped_queries
    );
    run!(
        "a14_reads_avoid_user_programs_and_inherited_repository",
        git_spec_support::settings::a14_reads_avoid_user_programs_and_inherited_repository
    );
    run!(
        "a15_git_settings_and_untracked_modes",
        git_spec_support::settings::a15_git_settings_and_untracked_modes
    );
    run!(
        "a16_literal_paths_and_folder",
        git_spec_support::settings::a16_literal_paths_and_folder
    );
    if failed {
        std::process::exit(1);
    }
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
