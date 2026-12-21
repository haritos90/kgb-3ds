//! Media types: of replies, and of files by their extension.

use crate::paths;

pub const TEXT_TYPE: &str = "text/plain; charset=utf-8";
pub const HTML_TYPE: &str = "text/html; charset=utf-8";
pub const JSON_TYPE: &str = "application/json; charset=utf-8";
pub const XML_TYPE: &str = "application/xml; charset=utf-8";
/// One JSON object per line.
pub const LINES_TYPE: &str = "application/x-ndjson; charset=utf-8";
pub const OCTET_STREAM: &str = "application/octet-stream";
/// A browser asks for a page with it in `Accept`.
pub const HTML_MEDIA: &str = "text/html";
/// Asked for in `Accept`, it makes every error JSON.
pub const JSON_MEDIA: &str = "application/json";
/// The body a PIN form posts.
pub const FORM_TYPE: &str = "application/x-www-form-urlencoded";
/// Content types by file extension.
const BY_EXTENSION: &[(&str, &str)] = &[
    ("html", HTML_TYPE),
    ("htm", HTML_TYPE),
    ("txt", TEXT_TYPE),
    ("log", TEXT_TYPE),
    ("ini", TEXT_TYPE),
    ("json", JSON_MEDIA),
    ("xml", "application/xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("mpo", "image/jpeg"),
    ("gif", "image/gif"),
    ("svg", "image/svg+xml"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
];

/// The content type of `path`, by its extension.
pub fn of_file(path: &str) -> &'static str {
    let extension = paths::name(path).rsplit_once('.').map_or("", |(_, extension)| extension);
    BY_EXTENSION.iter().find(|(known, _)| known.eq_ignore_ascii_case(extension)).map_or(OCTET_STREAM, |(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_follow_the_extension_in_any_case() {
        assert_eq!(
            (of_file("/a/Index.HTM"), of_file("/b.Jpeg"), of_file("/c.tar.zip")),
            (HTML_TYPE, "image/jpeg", "application/zip")
        );
        // A camera's MPO opens as its first JPEG.
        assert_eq!(of_file("/DCIM/HNI_0001.MPO"), "image/jpeg");
        assert_eq!((of_file("/png"), of_file("/d.e/f"), of_file("/g.")), (OCTET_STREAM, OCTET_STREAM, OCTET_STREAM));
    }
}
