use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) fn git_bytes_to_os_string(bytes: &[u8]) -> Result<OsString, String> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(OsString::from_vec(bytes.to_vec()))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes.to_vec())
            .map(OsString::from)
            .map_err(|_| "Git returned a non-UTF-8 path".to_owned())
    }
}

pub(crate) fn git_bytes_to_path(bytes: &[u8]) -> Result<PathBuf, String> {
    git_bytes_to_os_string(bytes).map(PathBuf::from)
}

pub(crate) fn git_bytes_to_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn trim_trailing_line_end(bytes: &[u8]) -> &[u8] {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes.strip_suffix(b"\r").unwrap_or(bytes)
}
