//! The app's decisions, in plain Rust (no Android needed, so they're tested on any computer).

pub const HOST: &str = "app.tarexen.invalid";
pub const PICK_FILE: i32 = 41;

/// (host, path) of an http(s) URL; the path has no query or fragment.
fn split_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].split('@').next_back()?.split(':').next()?;
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    Some((host, &tail[..path_end]))
}

pub fn is_app_url(url: &str) -> bool {
    split_url(url).is_some_and(|(host, _)| host.eq_ignore_ascii_case(HOST))
}

/// The asset to serve for a URL on the app's own address ("/" is the app), or None to let it load normally.
/// Never anything outside the app's files.
pub fn app_path(url: &str) -> Option<String> {
    let (host, path) = split_url(url)?;
    if !host.eq_ignore_ascii_case(HOST) {
        return None;
    }
    let path = if path.is_empty() || path == "/" { "/index.html" } else { path };
    let decoded = percent_decode(path);
    if decoded.split('/').any(|part| part == ".." || part.contains('\\')) {
        return Some("/index.html".into());
    }
    Some(decoded)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn mime_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" | "md" => "text/plain",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// A file name the phone's file system accepts.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download".into()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// Standard base64 (what FileReader.readAsDataURL gives); spaces and line breaks are ignored.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut acc = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            acc |= value(c)? << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if chunk.len() > 2 {
            out.push((acc >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_the_apps_own_files() {
        assert_eq!(app_path("https://app.tarexen.invalid/").as_deref(), Some("/index.html"));
        assert_eq!(app_path("https://app.tarexen.invalid").as_deref(), Some("/index.html"));
        assert_eq!(app_path("https://app.tarexen.invalid/index.html?x=1#top").as_deref(), Some("/index.html"));
        assert_eq!(app_path("https://APP.tarexen.invalid/img/a%20b.png").as_deref(), Some("/img/a b.png"));
        assert_eq!(app_path("https://app.tarexen.invalid/../secret").as_deref(), Some("/index.html"));
        assert_eq!(app_path("https://app.tarexen.invalid/%2e%2e/x").as_deref(), Some("/index.html"));
        assert_eq!(app_path("https://example.com/index.html"), None);
        assert_eq!(app_path("https://app.tarexen.invalid.evil.com/"), None);
        assert!(is_app_url("https://app.tarexen.invalid/x"));
        assert!(!is_app_url("https://ko-fi.com/tarexen"));
        assert!(!is_app_url("blob:https://app.tarexen.invalid/123"));
    }

    #[test]
    fn decodes_base64_like_the_browser_encodes_it() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(base64_decode("AAEC/w==").unwrap(), [0, 1, 2, 255]);
        assert_eq!(base64_decode("").unwrap(), b"");
        assert!(base64_decode("a").is_none());
        assert!(base64_decode("@@@@").is_none());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("my:app?.zip"), "my_app_.zip");
        assert_eq!(safe_file_name("../../x"), "_.._x");
        assert_eq!(safe_file_name("  "), "download");
        assert_eq!(mime_for("/a/B.PNG"), "image/png");
        assert_eq!(mime_for("/core.wasm"), "application/wasm");
    }
}
