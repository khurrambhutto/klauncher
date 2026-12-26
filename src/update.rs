//! Stable GitHub releases. All checks, downloads and installation run off the UI thread.
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};
use tempfile::NamedTempFile;

const LATEST: &str = "https://api.github.com/repos/khurrambhutto/klauncher/releases/latest";
const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize, Clone)]
struct Asset {
    name: String,
    digest: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Package {
    Image,
    Local,
    Deb,
    Rpm,
    Manual,
}

impl Package {
    fn detect(path: &Path) -> Self {
        if env::var_os("APPIMAGE").is_some_and(|image| path == Path::new(&image))
            && env::var_os("APPDIR")
                .is_some_and(|dir| env::current_exe().is_ok_and(|exe| exe.starts_with(dir)))
        {
            return Self::Image;
        }
        if env::var_os("HOME")
            .is_some_and(|home| path == PathBuf::from(home).join(".local/bin/klauncher"))
        {
            return Self::Local;
        }
        if path == Path::new("/usr/bin/klauncher") {
            for (kind, program, args) in [
                (Self::Deb, "dpkg-query", &["-S", "/usr/bin/klauncher"][..]),
                (
                    Self::Rpm,
                    "rpm",
                    &["-qf", "--qf", "%{NAME}", "/usr/bin/klauncher"][..],
                ),
            ] {
                if let Ok(out) = Command::new(program).args(args).output()
                    && out.status.success()
                    && out.stdout.split(|b| *b == b':').next() == Some(b"klauncher")
                {
                    return kind;
                }
            }
        }
        Self::Manual
    }

    fn filename(self, version: &Version, arch: &str) -> Option<String> {
        let deb = match arch {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            _ => return None,
        };
        Some(match self {
            Self::Image => format!("klauncher-{version}-{arch}.AppImage"),
            Self::Local => format!("klauncher-{version}-{arch}-linux.tar.gz"),
            Self::Deb => format!("klauncher_{version}_{deb}.deb"),
            Self::Rpm => format!("klauncher-{version}-1.{arch}.rpm"),
            Self::Manual => return None,
        })
    }
}

#[derive(Clone)]
pub struct Update {
    pub version: Version,
    package: Package,
    asset: Option<Asset>,
    path: PathBuf,
}

fn curl(seconds: &str) -> Command {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--connect-timeout",
        "10",
        "--max-time",
        seconds,
        "--user-agent",
        "klauncher",
    ]);
    cmd
}

impl Release {
    fn newer(&self, current: &Version) -> Option<Version> {
        let v = Version::parse(self.tag_name.strip_prefix('v')?).ok()?;
        (!self.draft && !self.prerelease && v.pre.is_empty() && v.cmp_precedence(current).is_gt())
            .then_some(v)
    }
}

fn installation_path() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    if env::var_os("APPDIR").is_some_and(|dir| exe.starts_with(dir)) {
        crate::setup::executable()
    } else {
        Ok(exe)
    }
}

pub enum Restart {
    Show(PathBuf),
    Background(PathBuf),
}

pub struct Installation {
    path: PathBuf,
    original: (u64, u64),
}

impl Installation {
    pub fn current() -> Option<Self> {
        let path = installation_path().ok()?;
        let image = path != env::current_exe().ok()?;
        if !image
            && path != Path::new("/usr/bin/klauncher")
            && path != Path::new("/usr/local/bin/klauncher")
            && !env::var_os("HOME")
                .is_some_and(|home| path == PathBuf::from(home).join(".local/bin/klauncher"))
        {
            return None;
        }
        let meta = fs::metadata(if image {
            &path
        } else {
            Path::new("/proc/self/exe")
        })
        .ok()?;
        Some(Self {
            path,
            original: (meta.dev(), meta.ino()),
        })
    }

    fn replaced(&self) -> bool {
        let Ok(meta) = fs::symlink_metadata(&self.path) else {
            return false;
        };
        meta.is_file() && meta.mode() & 0o111 != 0 && (meta.dev(), meta.ino()) != self.original
    }

    // A package manager may still be writing the new file. Check that it
    // can actually start without opening a window or connecting to our socket.
    pub async fn wait_for_replacement(&self) -> PathBuf {
        loop {
            async_io::Timer::after(std::time::Duration::from_secs(10)).await;
            if self.ready() {
                return self.path.clone();
            }
        }
    }

    fn ready(&self) -> bool {
        self.replaced()
            && Command::new(&self.path)
                .arg("--help")
                .output()
                .is_ok_and(|out| out.status.success() && out.stdout.starts_with(b"klauncher"))
    }
}

/// Shortest time between a check and another one caused by opening the window.
/// GitHub allows 60 unauthenticated requests per hour from one address.
const OPEN_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// Uses wall-clock time so that time spent suspended counts. A clock that
/// moved backwards makes a check due.
pub fn due_on_open(checked: SystemTime, now: SystemTime) -> bool {
    now.duration_since(checked)
        .map_or(true, |age| age >= OPEN_INTERVAL)
}

pub fn check() -> Result<Option<Update>> {
    let out = curl("20").arg(LATEST).output().context("Cannot run curl")?;
    ensure!(
        out.status.success(),
        "GitHub check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let release: Release = serde_json::from_slice(&out.stdout)?;
    let Some(version) = release.newer(&Version::parse(env!("CARGO_PKG_VERSION"))?) else {
        return Ok(None);
    };
    let path = installation_path()?;
    let package = Package::detect(&path);
    let asset = package
        .filename(&version, env::consts::ARCH)
        .and_then(|name| {
            release
                .assets
                .into_iter()
                .find(|a| a.name == name && a.digest.is_some())
        });
    Ok(Some(Update {
        version,
        package,
        asset,
        path,
    }))
}

fn verify(file: &mut fs::File, digest: &str) -> Result<()> {
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    ensure!(
        format!("sha256:{:x}", hash.finalize()) == digest,
        "Checksum mismatch"
    );
    Ok(())
}

impl Update {
    pub fn url(&self) -> String {
        format!("{RELEASES}/tag/v{}", self.version)
    }

    pub fn automatic(&self) -> bool {
        self.asset.is_some()
    }

    pub fn install(&self) -> Result<PathBuf> {
        let asset = self.asset.as_ref().context("No matching package")?;
        let dir = tempfile::tempdir()?;
        let download = dir.path().join(&asset.name);
        let url = format!("{RELEASES}/download/v{}/{}", self.version, asset.name);
        let status = curl("300").arg("-o").arg(&download).arg(url).status()?;
        ensure!(status.success(), "Download failed");
        verify(
            &mut fs::File::open(&download)?,
            asset.digest.as_deref().context("Missing checksum")?,
        )?;
        match self.package {
            Package::Deb | Package::Rpm => {
                let args: &[&str] = if self.package == Package::Deb {
                    &["/usr/bin/dpkg", "--refuse-downgrade", "--install"]
                } else {
                    &["/usr/bin/rpm", "-U"]
                };
                let status = Command::new("pkexec").args(args).arg(download).status()?;
                ensure!(status.success(), "Installation cancelled or failed");
            }
            Package::Image | Package::Local => {
                let mut staged =
                    NamedTempFile::new_in(self.path.parent().context("Invalid install path")?)?;
                if self.package == Package::Image {
                    io::copy(&mut fs::File::open(download)?, &mut staged)?;
                } else {
                    let root = asset.name.trim_end_matches(".tar.gz");
                    let status = Command::new("tar")
                        .arg("-xOzf")
                        .arg(download)
                        .arg(format!("{root}/bin/klauncher"))
                        .stdout(Stdio::from(staged.as_file().try_clone()?))
                        .status()?;
                    ensure!(
                        status.success() && staged.as_file().metadata()?.len() > 0,
                        "Extraction failed"
                    );
                }
                staged
                    .as_file()
                    .set_permissions(fs::Permissions::from_mode(0o755))?;
                staged.as_file().sync_all()?;
                staged.persist(&self.path)?;
            }
            Package::Manual => anyhow::bail!("Manual installation required"),
        }
        Ok(self.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_executable_replacement_but_ignores_missing_or_incomplete_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("klauncher");
        fs::write(&path, "original").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let old = fs::File::open(&path).unwrap();
        let meta = old.metadata().unwrap();
        let install = Installation {
            path: path.clone(),
            original: (meta.dev(), meta.ino()),
        };
        assert!(!install.replaced());
        fs::remove_file(&path).unwrap();
        assert!(!install.replaced());
        fs::write(&path, "incomplete").unwrap();
        assert!(!install.replaced());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(install.replaced());
        assert!(!install.ready());
    }

    #[test]
    fn opening_checks_again_only_after_the_interval() {
        let checked = SystemTime::now();
        assert!(!due_on_open(checked, checked));
        assert!(!due_on_open(
            checked,
            checked + OPEN_INTERVAL - Duration::from_secs(1)
        ));
        assert!(due_on_open(checked, checked + OPEN_INTERVAL));
        assert!(due_on_open(checked, checked - Duration::from_secs(1)));
    }

    #[test]
    fn only_newer_stable_tags() {
        let mut release = Release {
            tag_name: String::new(),
            draft: false,
            prerelease: false,
            assets: vec![],
        };
        let current = Version::new(0, 4, 1);
        for tag in ["v0.4.1", "v0.3.9", "v1.0.0-beta", "v0.4.1+build", "bad"] {
            release.tag_name = tag.into();
            assert!(release.newer(&current).is_none());
        }
        release.tag_name = "v0.10.0".into();
        assert!(release.newer(&current).is_some());
        release.prerelease = true;
        assert!(release.newer(&current).is_none());
        release.prerelease = false;
        release.draft = true;
        assert!(release.newer(&current).is_none());
    }

    #[test]
    fn workflow_names() {
        let v = Version::new(1, 2, 3);
        for (kind, arch, name) in [
            (Package::Image, "x86_64", "klauncher-1.2.3-x86_64.AppImage"),
            (
                Package::Local,
                "aarch64",
                "klauncher-1.2.3-aarch64-linux.tar.gz",
            ),
            (Package::Deb, "aarch64", "klauncher_1.2.3_arm64.deb"),
            (Package::Rpm, "x86_64", "klauncher-1.2.3-1.x86_64.rpm"),
        ] {
            assert_eq!(kind.filename(&v, arch).as_deref(), Some(name));
        }
        assert!(Package::Deb.filename(&v, "arm").is_none());
    }

    #[test]
    fn rejects_changed_downloads() {
        let file = NamedTempFile::new().unwrap();
        let digest = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        verify(&mut file.reopen().unwrap(), digest).unwrap();
        fs::write(file.path(), b"changed").unwrap();
        assert!(verify(&mut file.reopen().unwrap(), digest).is_err());
    }
}
