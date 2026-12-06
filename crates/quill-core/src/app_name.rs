//! The display name used by the app and its libraries.

/// Insert the build's display name between literal fragments.
#[macro_export]
macro_rules! app_text {
    ($first:literal $(, $rest:literal)+ $(,)?) => {{
        #[cfg(debug_assertions)]
        { concat!($first $(, "Quill Debug", $rest)+) }
        #[cfg(not(debug_assertions))]
        { concat!($first $(, "Quill", $rest)+) }
    }};
}

/// Display name for this build, independent of the settings profile.
pub const APP_NAME: &str = app_text!("", "");
