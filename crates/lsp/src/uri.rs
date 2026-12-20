use aide_workspace::normalize_path;

/// `file://` URI of an absolute path.
pub fn path_to_uri(path: &str) -> String {
    let path = normalize_path(path);
    let mut uri = String::from("file://");

    if !path.starts_with('/') {
        uri.push('/');
    }

    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => uri.push(byte as char),
            other => uri.push_str(&format!("%{other:02X}")),
        }
    }

    uri
}

/// Path of a `file://` URI, normalized like every path in the IDE.
pub fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();

    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }

        let hex = [input.next()?, input.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }

    let path = String::from_utf8(bytes).ok()?;
    let has_drive = path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':';
    Some(normalize_path(if has_drive { &path[1..] } else { &path }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_windows_and_unix_paths() {
        assert_eq!(path_to_uri("C:\\w\\my file.c"), "file:///C:/w/my%20file.c");
        assert_eq!(uri_to_path("file:///c%3A/w/my%20file.c").as_deref(), Some("C:/w/my file.c"));
        assert_eq!(uri_to_path("file:///C:/w/a.c").as_deref(), Some("C:/w/a.c"));
        assert_eq!(path_to_uri("/home/u/a.rs"), "file:///home/u/a.rs");
        assert_eq!(uri_to_path("file:///home/u/a.rs").as_deref(), Some("/home/u/a.rs"));
        assert_eq!(uri_to_path("untitled:1"), None);
    }
}
