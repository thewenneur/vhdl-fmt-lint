//! Updates the plugin from the latest GitHub release: the release's zip for
//! this architecture, checked against its `SHA256SUMS`, replaces
//! `vfl_npp.dll`. Windows lets a loaded DLL be renamed but not overwritten,
//! so the loaded one moves to `vfl_npp.dll.old` (removed at the next start)
//! and the new one takes its name; Notepad++ loads it when it starts again.
//!
//! The network and the zip are left to the caller, so that this is tested
//! without either.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Redirects to the latest release's tag page: read from its `location`
/// header rather than the API, which allows 60 requests an hour per IP.
pub const LATEST: &str = "https://github.com/thewenneur/vhdl-fmt-lint/releases/latest";
const RELEASES: &str = "https://github.com/thewenneur/vhdl-fmt-lint/releases/download";

/// Whether version `a` (`x.y.z`) comes after `b`.
pub fn is_newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

/// The version of the latest release, from the headers of [`LATEST`].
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

/// The release zip of `version` for this build's architecture.
pub fn asset(version: &str) -> String {
    let arch = if cfg!(target_arch = "x86") {
        "x86"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    format!("vfl_npp-v{version}-{arch}.zip")
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The SHA-256 that `checksums`, as `sha256sum` writes them, give `file`.
fn checksum_of<'a>(checksums: &'a str, file: &str) -> Option<&'a str> {
    checksums.lines().find_map(|line| {
        let (sum, name) = line.trim().split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file).then_some(sum)
    })
}

/// Downloads a URL, or takes the DLL out of a release zip.
pub type Fetch<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;
pub type Extract<'a> = &'a dyn Fn(&[u8]) -> Result<Vec<u8>, String>;

/// Where the replaced DLL goes until the next start.
pub fn old_path(dll: &Path) -> PathBuf {
    dll.with_extension("dll.old")
}

/// What [`update`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    UpToDate,
    /// The release with this version replaces the DLL from the next start.
    Installed(String),
    /// The DLL's folder (Program Files, say) needs an administrator: the
    /// checked DLL of the release waits at `staged` for [`admin_swap`].
    NeedsAdmin {
        version: String,
        staged: PathBuf,
    },
}

/// Installs the latest release over `dll` when it is newer than `current`.
/// `head` gives the response headers of a URL, unfollowed; `get` downloads
/// a URL; `extract` takes `vfl_npp/vfl_npp.dll` out of a release zip.
pub fn update(
    dll: &Path,
    current: &str,
    head: Fetch,
    get: Fetch,
    extract: Extract,
) -> Result<Outcome, String> {
    let headers = String::from_utf8_lossy(&head(LATEST)?).into_owned();
    let latest = latest_version(&headers).ok_or("GitHub named no latest release")?;
    if !is_newer(&latest, current) {
        return Ok(Outcome::UpToDate);
    }
    install(dll, &latest, get, extract).map_err(|e| format!("vfl {latest}: {e}"))
}

fn install(dll: &Path, latest: &str, get: Fetch, extract: Extract) -> Result<Outcome, String> {
    let file = asset(latest);
    let base = format!("{RELEASES}/v{latest}");
    let checksums = String::from_utf8_lossy(&get(&format!("{base}/SHA256SUMS"))?).into_owned();
    let expected = checksum_of(&checksums, &file)
        .ok_or_else(|| format!("the SHA256SUMS of v{latest} has no line for {file}"))?;
    let zip = get(&format!("{base}/{file}"))?;
    let actual = sha256_hex(&zip);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!("{file} does not match SHA256SUMS"));
    }
    let content = extract(&zip)?;
    let staged = std::env::temp_dir().join(format!("vfl_npp-v{latest}.dll"));
    std::fs::write(&staged, content).map_err(|e| format!("writing {}: {e}", staged.display()))?;
    let result = swap(&staged, dll);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(&staged);
            Ok(Outcome::Installed(latest.to_string()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(Outcome::NeedsAdmin {
            version: latest.to_string(),
            staged,
        }),
        Err(e) => {
            let _ = std::fs::remove_file(&staged);
            Err(format!("replacing {}: {e}", dll.display()))
        }
    }
}

/// Puts `new` in place of `dll`, whose loaded copy moves to [`old_path`].
fn swap(new: &Path, dll: &Path) -> std::io::Result<()> {
    // Copied under another name first, so that no half-written DLL is loaded.
    let partial = dll.with_extension("dll.partial");
    std::fs::copy(new, &partial)?;
    let old = old_path(dll);
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(dll, &old) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, dll).inspect_err(|_| {
        // Put the loaded DLL back, so that Notepad++ still finds a plugin.
        let _ = std::fs::rename(&old, dll);
    })
}

/// The `cmd.exe` arguments that do [`swap`] as an administrator, the
/// loaded DLL put back if the copy fails. Paths of Windows cannot hold `"`.
pub fn admin_swap(staged: &Path, dll: &Path) -> String {
    let (new, dll, old) = (
        staged.display(),
        dll.display(),
        old_path(dll).display().to_string(),
    );
    format!(
        "/d /c (del /f /q \"{old}\" 2>nul) & \
         (move /y \"{dll}\" \"{old}\" && copy /y /b \"{new}\" \"{dll}\" || move /y \"{old}\" \"{dll}\") & \
         del /f /q \"{new}\""
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::os::windows::ffi::OsStrExt;

    #[test]
    fn versions() {
        assert!(is_newer("0.16.0", "0.15.0"));
        assert!(is_newer("0.15.10", "0.15.9"));
        assert!(!is_newer("0.15.0", "0.15.0"));
        assert!(!is_newer("0.14.1", "0.15.0"));
        let headers = |tag: &str| {
            format!(
                "HTTP/1.1 302 Found\r\nLocation: https://github.com/o/r/releases/tag/{tag}\r\n\r\n"
            )
        };
        assert_eq!(latest_version(&headers("v1.2.3")).as_deref(), Some("1.2.3"));
        assert_eq!(latest_version(&headers("nightly")), None);
        assert_eq!(latest_version(&headers("v1.2")), None);
        assert_eq!(latest_version("HTTP/1.1 200 OK\r\n\r\n"), None);
    }

    /// The tests that update share the staged file in the temp directory.
    static STAGED: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serve(zip: &'static [u8], sum: String) -> impl Fn(&str) -> Result<Vec<u8>, String> {
        move |url: &str| {
            Ok(if url == LATEST {
                b"location: https://github.com/o/r/releases/tag/v99.0.0\r\n".to_vec()
            } else if url.ends_with("/SHA256SUMS") {
                format!("{sum}  {}\n", asset("99.0.0")).into_bytes()
            } else {
                assert!(
                    url.ends_with(&format!("/v99.0.0/{}", asset("99.0.0"))),
                    "{url}"
                );
                zip.to_vec()
            })
        }
    }

    #[test]
    fn replaces_the_dll() {
        let _staged = STAGED.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dll = dir.path().join("vfl_npp.dll");
        std::fs::write(&dll, "old").unwrap();
        let extract = |zip: &[u8]| Ok(zip.iter().rev().copied().collect());

        // Up to date: nothing is downloaded but the version.
        let up_to_date = |url: &str| {
            assert_eq!(url, LATEST);
            Ok(b"location: https://github.com/o/r/releases/tag/v0.1.0\r\n".to_vec())
        };
        assert_eq!(
            update(&dll, "0.1.0", &up_to_date, &up_to_date, &extract),
            Ok(Outcome::UpToDate)
        );

        // A zip that does not match its checksum is not installed.
        let bad = serve(b"wen", "0".repeat(64));
        assert!(
            update(&dll, "0.1.0", &bad, &bad, &extract)
                .unwrap_err()
                .contains("does not match")
        );
        assert_eq!(std::fs::read(&dll).unwrap(), b"old");

        let good = serve(b"wen", sha256_hex(b"wen"));
        assert_eq!(
            update(&dll, "0.1.0", &good, &good, &extract),
            Ok(Outcome::Installed("99.0.0".into()))
        );
        assert_eq!(std::fs::read(&dll).unwrap(), b"new");
        assert_eq!(std::fs::read(old_path(&dll)).unwrap(), b"old");
    }

    /// A folder only an administrator may change leaves the DLL staged.
    #[cfg(unix)]
    #[test]
    fn read_only_folder_needs_admin() {
        let _staged = STAGED.lock().unwrap();
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dll = dir.path().join("vfl_npp.dll");
        std::fs::write(&dll, "old").unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        if std::fs::write(dir.path().join("probe"), "").is_ok() {
            return; // root writes anyway
        }
        let good = serve(b"wen", sha256_hex(b"wen"));
        let extract = |zip: &[u8]| Ok(zip.iter().rev().copied().collect());
        let outcome = update(&dll, "0.1.0", &good, &good, &extract);
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let Ok(Outcome::NeedsAdmin { version, staged }) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(version, "99.0.0");
        assert_eq!(std::fs::read(&staged).unwrap(), b"new");
        assert_eq!(std::fs::read(&dll).unwrap(), b"old");
        let _ = std::fs::remove_file(staged);
    }

    #[test]
    fn admin_swap_moves_then_copies() {
        let args = admin_swap(Path::new(r"C:\T\n.dll"), Path::new(r"C:\P\vfl_npp.dll"));
        assert!(
            args.contains(r#"move /y "C:\P\vfl_npp.dll" "C:\P\vfl_npp.dll.old" && copy /y /b "C:\T\n.dll" "C:\P\vfl_npp.dll""#),
            "{args}"
        );
    }

    /// The swap works while the DLL is loaded, as Notepad++ has it.
    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn replaces_a_loaded_dll() {
        let _staged = STAGED.lock().unwrap();
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
        }
        let dir = tempfile::tempdir().unwrap();
        let dll = dir.path().join("vfl_npp.dll");
        let root = std::env::var("SystemRoot").unwrap();
        std::fs::copy(format!("{root}\\System32\\version.dll"), &dll).unwrap();
        let name: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated path; version.dll runs no code worth fearing.
        assert!(!unsafe { LoadLibraryW(name.as_ptr()) }.is_null());
        let good = serve(b"wen", sha256_hex(b"wen"));
        let extract = |zip: &[u8]| Ok(zip.iter().rev().copied().collect());
        assert_eq!(
            update(&dll, "0.1.0", &good, &good, &extract),
            Ok(Outcome::Installed("99.0.0".into()))
        );
        assert_eq!(std::fs::read(&dll).unwrap(), b"new");
        // The loaded copy cannot go until the process ends.
        assert!(old_path(&dll).exists());
        std::mem::forget(dir);
    }
}
