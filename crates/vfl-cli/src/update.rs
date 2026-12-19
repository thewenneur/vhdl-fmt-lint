//! `vfl update`: replaces this binary with the one of the latest GitHub
//! release, its archive checked against the release's `SHA256SUMS`, as the
//! editor plugins do. `curl` and `tar` do the network and the archive (both
//! ship with Linux, macOS and Windows 10+), so no HTTP or archive crate is
//! needed. The latest version is read from the `releases/latest` redirect,
//! which is not rate-limited like the GitHub API.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

const REPO: &str = "https://github.com/thewenneur/vhdl-fmt-lint";

/// Whether version `a` (`x.y.z`) comes after `b`.
fn is_newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

/// The version in the `location` header of the `releases/latest` redirect.
fn latest_version(headers: &str) -> Option<String> {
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

/// The release target of this build, as `release.yml` names it.
fn target() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        _ => return None,
    })
}

/// The SHA-256 that `checksums`, as `sha256sum` writes them, give `file`.
fn checksum_of<'a>(checksums: &'a str, file: &str) -> Option<&'a str> {
    checksums.lines().find_map(|line| {
        let (sum, name) = line.trim().split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file).then_some(sum)
    })
}

fn curl(args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--retry",
            "2",
        ])
        .args(args)
        .output()
        .context("running curl (is it installed?)")?;
    if !output.status.success() {
        bail!(
            "curl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

/// Updates the running binary; with `check`, only says whether there is a
/// newer release. Returns whether the binary is up to date afterwards.
pub fn run(check: bool) -> Result<bool> {
    let current = env!("CARGO_PKG_VERSION");
    let headers = curl(&["--head", &format!("{REPO}/releases/latest")])?;
    let latest = latest_version(&String::from_utf8_lossy(&headers))
        .context("the latest release has no version tag")?;
    if !is_newer(&latest, current) {
        println!("vfl {current} is up to date");
        return Ok(true);
    }
    if check {
        println!("vfl {latest} is available (this is {current}); run `vfl update`");
        return Ok(false);
    }
    let target = target().context("no release binary is built for this platform")?;
    let exe = std::env::current_exe().context("finding this binary")?;
    install(&exe, &latest, target).with_context(|| format!("installing vfl {latest}"))?;
    println!("vfl {current} -> {latest}: {}", exe.display());
    Ok(true)
}

fn install(exe: &Path, version: &str, target: &str) -> Result<()> {
    let name = format!("vfl-v{version}-{target}");
    let file = format!(
        "{name}{}",
        if target.contains("windows") {
            ".zip"
        } else {
            ".tar.gz"
        }
    );
    let base = format!("{REPO}/releases/download/v{version}");
    let dir = std::env::temp_dir().join(format!("vfl-update-{}", std::process::id()));
    // Not `create_dir_all`: a folder made beforehand by another user of the
    // machine, with links or a binary of theirs in it, must not be used.
    std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let result = (|| {
        let checksums = curl(&["--fail", "--location", &format!("{base}/SHA256SUMS")])?;
        let checksums = String::from_utf8_lossy(&checksums);
        let expected = checksum_of(&checksums, &file)
            .with_context(|| format!("the SHA256SUMS of v{version} has no line for {file}"))?;
        let archive = dir.join(&file);
        let data = curl(&["--fail", "--location", &format!("{base}/{file}")])?;
        if !Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            .eq_ignore_ascii_case(expected)
        {
            bail!("{file} does not match SHA256SUMS");
        }
        std::fs::write(&archive, data)?;
        // bsdtar (macOS, Windows) reads zips too; GNU tar detects gzip.
        let status = Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&dir)
            .status()
            .context("running tar (is it installed?)")?;
        if !status.success() {
            bail!("tar could not extract {file}");
        }
        let new = dir.join(&name).join(exe_name());
        swap(&new, exe).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => anyhow::anyhow!(
                "no permission to replace {}: run `vfl update` as an administrator (sudo)",
                exe.display()
            ),
            _ => anyhow::anyhow!("replacing {}: {e}", exe.display()),
        })
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "vfl.exe" } else { "vfl" }
}

/// Where the replaced binary goes: Windows lets a running binary be renamed
/// but not overwritten or deleted, so it stays there until the next update.
fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Puts `new` in place of `exe`, which keeps running from [`old_path`].
fn swap(new: &Path, exe: &Path) -> std::io::Result<()> {
    // Copied next to `exe` first, so that a rename (same file system) puts
    // it in place and no half-written binary is ever at `exe`.
    let partial = exe.with_extension("partial");
    std::fs::copy(new, &partial)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))?;
    }
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, exe).inspect_err(|_| {
        let _ = std::fs::rename(&old, exe);
    })?;
    // Gone on Unix; on Windows the running binary cannot be deleted yet.
    let _ = std::fs::remove_file(&old);
    Ok(())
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

    #[test]
    fn refuses_a_folder_made_beforehand() {
        let dir = std::env::temp_dir().join(format!("vfl-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(exe_name());
        let err = install(&exe, "9.9.9", "x86_64-unknown-linux-musl").unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(format!("{err:#}").contains("creating"), "{err:#}");
    }

    #[test]
    fn swap_replaces_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let (new, exe) = (dir.path().join("new"), dir.path().join(exe_name()));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&exe, "old").unwrap();
        swap(&new, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert!(!exe.with_extension("partial").exists());
    }
}
