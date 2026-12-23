//! Window title rules of spec 08 B14 and E4.

use crate::texts::APP_DISPLAY_NAME;

/// Build the window title from the open project and thread titles.
pub fn window_title(project_title: Option<&str>, thread_title: Option<&str>) -> String {
    let Some(thread) = non_blank(thread_title) else {
        return APP_DISPLAY_NAME.to_string();
    };
    match non_blank(project_title) {
        Some(project) => format!("{project} / {thread}"),
        None => thread.to_string(),
    }
}

fn non_blank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b14_a7_project_and_thread_title_join_with_a_slash() {
        assert_eq!(
            window_title(Some("Project"), Some("Thread")),
            "Project / Thread"
        );
    }

    #[test]
    fn b14_a7_thread_without_project_uses_the_thread_title() {
        assert_eq!(window_title(None, Some("Thread")), "Thread");
        assert_eq!(window_title(Some("  "), Some("Thread")), "Thread");
    }

    #[test]
    fn b14_a7_no_open_thread_uses_the_app_display_name() {
        assert_eq!(window_title(None, None), APP_DISPLAY_NAME);
        assert_eq!(window_title(Some("Project"), None), APP_DISPLAY_NAME);
    }

    #[test]
    fn b14_e4_blank_title_falls_back_to_the_app_display_name() {
        assert_eq!(window_title(Some("Project"), Some(" ")), APP_DISPLAY_NAME);
        assert_eq!(window_title(Some(" "), Some("")), APP_DISPLAY_NAME);
    }
}
