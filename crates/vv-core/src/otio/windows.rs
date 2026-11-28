//! `file://` URLs of Windows paths (RFC 8089, as Resolve writes them):
//! `C:\a b` is `file:///C:/a%20b`, `\\host\share\x` is `file://host/share/x`.

use std::path::Path;

pub(super) fn file_url(path: &Path) -> String {
    // A path rooted without a drive (`\tmp\a`) stays so: `absolute` would
    // tie it to the current drive.
    let path = if path.has_root() {
        path.to_path_buf()
    } else {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    };
    let text = path.to_string_lossy().replace('\\', "/");
    let text = match text.strip_prefix("//?/") {
        Some(verbatim) => verbatim
            .strip_prefix("UNC/")
            .map_or_else(|| verbatim.to_owned(), |unc| format!("//{unc}")),
        None => text,
    };
    let body = match text.strip_prefix("//") {
        Some(unc) => unc.to_owned(),
        None if text.starts_with('/') => text,
        None => format!("/{text}"),
    };
    let mut url = String::from("file://");
    for byte in body.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                url.push(byte as char)
            }
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// The Windows path of a decoded `file://` URL path. Also takes the forms
/// other tools write: `C|/x`, a drive without the leading slash, the
/// four-slash UNC `//host/share`.
pub(super) fn native_path(url_path: &str) -> String {
    let path = url_path.replace('\\', "/");
    let is_drive =
        |s: &[u8]| s.len() >= 2 && s[0].is_ascii_alphabetic() && matches!(s[1], b':' | b'|');
    let native = if path.starts_with('/') && is_drive(&path.as_bytes()[1..]) {
        format!("{}:{}", &path[1..2], &path[3..])
    } else if is_drive(path.as_bytes()) {
        format!("{}:{}", &path[..1], &path[2..])
    } else if path.starts_with('/') {
        path
    } else {
        format!("//{path}")
    };
    native.replace('/', "\\")
}

#[cfg(test)]
#[path = "../tests/otio/windows.rs"]
mod tests;
