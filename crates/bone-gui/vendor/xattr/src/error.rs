use std::error::Error;
use std::fmt;

#[derive(Copy, Clone, Debug)]
pub struct UnsupportedPlatformError;

impl Error for UnsupportedPlatformError {
    fn description(&self) -> &str {
        "unsupported platform"
    }
}

impl fmt::Display for UnsupportedPlatformError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "unsupported platform, please file a bug at `https://github.com/Stebalien/xattr'"
        )
    }
}
