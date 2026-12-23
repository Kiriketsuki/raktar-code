use std::ffi::OsString;
use std::path::PathBuf;

use raktar_launch::{HomeFolderError, home_folder_from_env};

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(*value))
    }
}

#[cfg(windows)]
#[test]
fn b48_home_folder_reads_user_profile_from_environment() {
    let found = home_folder_from_env(env(&[("USERPROFILE", r"C:\Users\person")]));
    assert_eq!(found, Ok(PathBuf::from(r"C:\Users\person")));
}

#[cfg(windows)]
#[test]
fn b48_home_folder_falls_back_to_drive_and_path() {
    let found = home_folder_from_env(env(&[("HOMEDRIVE", "D:"), ("HOMEPATH", r"\Users\person")]));
    assert_eq!(found, Ok(PathBuf::from(r"D:\Users\person")));
}

#[cfg(windows)]
#[test]
fn b48_home_folder_is_unavailable_without_environment_value() {
    assert_eq!(
        home_folder_from_env(env(&[])),
        Err(HomeFolderError::Unavailable)
    );
    assert_eq!(
        home_folder_from_env(env(&[("USERPROFILE", "")])),
        Err(HomeFolderError::Unavailable)
    );
    assert_eq!(
        home_folder_from_env(env(&[("HOMEDRIVE", "D:")])),
        Err(HomeFolderError::Unavailable)
    );
}

#[cfg(not(windows))]
#[test]
fn b48_home_folder_reads_home_from_environment() {
    let found = home_folder_from_env(env(&[("HOME", "/home/person")]));
    assert_eq!(found, Ok(PathBuf::from("/home/person")));
}

#[cfg(not(windows))]
#[test]
fn b48_home_folder_is_unavailable_without_home() {
    assert_eq!(
        home_folder_from_env(env(&[])),
        Err(HomeFolderError::Unavailable)
    );
    assert_eq!(
        home_folder_from_env(env(&[("HOME", "")])),
        Err(HomeFolderError::Unavailable)
    );
}

#[test]
fn home_folder_error_exposes_tag_and_message() {
    assert_eq!(
        HomeFolderError::Unavailable.tag(),
        "home-folder-unavailable"
    );
    assert_eq!(
        HomeFolderError::Unavailable.message(),
        "the home folder of the person is unavailable"
    );
    assert_eq!(HomeFolderError::NotFolder.tag(), "home-folder-not-a-folder");
    assert_eq!(
        HomeFolderError::NotFolder.message(),
        "the home folder of the person is not a folder"
    );
}
