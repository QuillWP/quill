//! Errors from the window system. The page always makes a window, so
//! these are here for the interface's sake.

use std::fmt;

#[derive(Debug)]
pub struct NotSupportedError;

#[derive(Debug)]
pub struct OsError;

#[derive(Debug)]
pub struct EventLoopError;

#[derive(Debug)]
pub enum ExternalError {
    NotSupported(NotSupportedError),
}

macro_rules! errors {
    ($($name:ident: $text:literal,)*) => {
        $(impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str($text)
            }
        }
        impl std::error::Error for $name {})*
    };
}

errors! {
    NotSupportedError: "a browser page cannot do this",
    OsError: "the browser refused",
    EventLoopError: "the page could not start",
    ExternalError: "a browser page cannot do this",
}
