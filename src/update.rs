//! Stable GitHub releases. All checks, downloads and installation run off the UI thread.
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
    let exe = env::current_exe()?;
    let path = if env::var_os("APPDIR").is_some_and(|dir| exe.starts_with(dir)) {
        crate::setup::executable()?
    } else {
        exe
    };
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
