//! Reading GitHub releases, for `vfl update` and the editor plugins that
//! update themselves: one copy, so that they read the same tags and sums.

/// Whether version `a` (`x.y.z`) comes after `b`.
pub fn is_newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

/// The version in the `location` header of the `releases/latest` redirect.
pub fn latest_version(headers: &str) -> Option<String> {
    let location = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("location")
            .then(|| value.trim())
    })?;
    let version = location.rsplit_once("/tag/v")?.1;
    let valid = version.split('.').count() == 3
        && version
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    valid.then(|| version.to_string())
}

/// The SHA-256 that `checksums`, as `sha256sum` writes them, give `file`.
pub fn checksum_of<'a>(checksums: &'a str, file: &str) -> Option<&'a str> {
    checksums.lines().find_map(|line| {
        let (sum, name) = line.trim().split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file).then_some(sum)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_from_redirect() {
        let headers = "HTTP/2 302\r\ndate: x\r\nLocation: https://github.com/o/r/releases/tag/v0.17.0\r\n\r\n";
        assert_eq!(latest_version(headers).as_deref(), Some("0.17.0"));
        assert_eq!(
            latest_version("location: https://github.com/o/r/releases/tag/v1.2"),
            None
        );
        assert_eq!(latest_version("HTTP/2 200\r\n"), None);
    }

    #[test]
    fn newer_versions() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.17.0", "0.17.0"));
        assert!(!is_newer("0.16.1", "0.17.0"));
    }

    #[test]
    fn checksum_lines() {
        let sums = "abc  vfl-v1.0.0-x86_64-pc-windows-msvc.zip\ndef *vfl-v1.0.0-x86_64-apple-darwin.tar.gz\n";
        assert_eq!(
            checksum_of(sums, "vfl-v1.0.0-x86_64-apple-darwin.tar.gz"),
            Some("def")
        );
        assert_eq!(checksum_of(sums, "vfl-v1.0.0-x86_64-apple-darwin"), None);
    }
}
