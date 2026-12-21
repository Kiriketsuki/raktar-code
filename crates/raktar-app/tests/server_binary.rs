use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use raktar_app::server_binary::{ServerBinaryError, resolve_server_binary, server_executable_name};

fn path(text: impl AsRef<Path>) -> PathBuf {
    text.as_ref().to_path_buf()
}

fn server_name() -> String {
    server_executable_name()
}

#[test]
fn environment_override_comes_first() {
    let override_path = path("custom/raktar-server.exe");
    let current = path("app/raktar.exe");
    let sibling = path(format!("app/{}", server_name()));
    let found = resolve_server_binary(
        Some(override_path.as_path()),
        Some(current.as_path()),
        &|candidate| candidate == override_path || candidate == sibling,
    )
    .expect("override");
    assert_eq!(found, override_path);
}

#[test]
fn missing_or_empty_override_is_an_error() {
    let missing = path("custom/missing.exe");
    let current = path("app/raktar.exe");
    let sibling = path(format!("app/{}", server_name()));
    assert_eq!(
        resolve_server_binary(
            Some(missing.as_path()),
            Some(current.as_path()),
            &|candidate| candidate == sibling,
        ),
        Err(ServerBinaryError::OverrideNotFound(missing))
    );
    assert_eq!(
        resolve_server_binary(Some(Path::new("")), Some(current.as_path()), &|_| true),
        Err(ServerBinaryError::EmptyOverride)
    );
}

#[test]
fn sibling_binary_is_used_in_packaged_builds() {
    let current = path("package/bin/raktar.exe");
    let sibling = path(format!("package/bin/{}", server_name()));
    let found = resolve_server_binary(None, Some(current.as_path()), &|candidate| {
        candidate == sibling
    })
    .expect("sibling");
    assert_eq!(found, sibling);
}

#[test]
fn cargo_profile_folder_is_used_from_deps_tests() {
    let current = path("target/debug/deps/raktar_app-abc123.exe");
    let profile_binary = path(format!("target/debug/{}", server_name()));
    let found = resolve_server_binary(None, Some(current.as_path()), &|candidate| {
        candidate == profile_binary
    })
    .expect("profile binary");
    assert_eq!(found, profile_binary);
}

#[test]
fn cargo_profile_folder_is_found_from_the_build_layout() {
    let current = path("target/debug/build/raktar-app/abc/out/test.exe");
    let profile_binary = path(format!("target/debug/{}", server_name()));
    let found = resolve_server_binary(None, Some(current.as_path()), &|candidate| {
        candidate == profile_binary
    })
    .expect("profile binary");
    assert_eq!(found, profile_binary);
}

#[test]
fn missing_binary_is_reported() {
    let current = path("target/debug/raktar.exe");
    assert_eq!(
        resolve_server_binary(None, Some(current.as_path()), &|_| false),
        Err(ServerBinaryError::NotFound)
    );
    assert_eq!(
        resolve_server_binary(None, None, &|_| false),
        Err(ServerBinaryError::NotFound)
    );
}

#[test]
fn executable_name_has_the_platform_suffix() {
    let name = server_executable_name();
    assert_eq!(
        name,
        format!("raktar-server{}", std::env::consts::EXE_SUFFIX)
    );
    assert!(Path::new(&name).file_name() == Some(OsStr::new(&name)));
}
