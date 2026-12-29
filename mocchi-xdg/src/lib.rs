//! XDG Base Directory Specification 路径解析。
//!
//! 所有目录都经由这里解析，确保空值、相对路径等无效环境变量按规范被忽略，
//! 且回退路径不会落到当前工作目录。

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const APP_NAME: &str = "mocchi";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseDir {
    Config,
    Data,
    State,
    Cache,
}

impl BaseDir {
    pub fn home(self) -> PathBuf {
        match self {
            Self::Config => resolve("XDG_CONFIG_HOME", ".config"),
            Self::Data => resolve("XDG_DATA_HOME", ".local/share"),
            Self::State => resolve("XDG_STATE_HOME", ".local/state"),
            Self::Cache => resolve("XDG_CACHE_HOME", ".cache"),
        }
    }

    pub fn app_dir(self) -> PathBuf {
        self.home().join(APP_NAME)
    }

    pub fn join(self, path: impl AsRef<Path>) -> PathBuf {
        self.app_dir().join(path)
    }
}

pub fn config_home() -> PathBuf {
    BaseDir::Config.home()
}

pub fn data_home() -> PathBuf {
    BaseDir::Data.home()
}

pub fn state_home() -> PathBuf {
    BaseDir::State.home()
}

pub fn cache_home() -> PathBuf {
    BaseDir::Cache.home()
}

pub fn config_dir() -> PathBuf {
    BaseDir::Config.app_dir()
}

pub fn data_dir() -> PathBuf {
    BaseDir::Data.app_dir()
}

pub fn state_dir() -> PathBuf {
    BaseDir::State.app_dir()
}

pub fn cache_dir() -> PathBuf {
    BaseDir::Cache.app_dir()
}

pub fn config_file(path: impl AsRef<Path>) -> PathBuf {
    BaseDir::Config.join(path)
}

pub fn data_file(path: impl AsRef<Path>) -> PathBuf {
    BaseDir::Data.join(path)
}

pub fn state_file(path: impl AsRef<Path>) -> PathBuf {
    BaseDir::State.join(path)
}

pub fn cache_file(path: impl AsRef<Path>) -> PathBuf {
    BaseDir::Cache.join(path)
}

/// 应用自己的调试路径覆盖；只忽略空值，允许调用方使用相对路径。
pub fn env_path(name: &str) -> Option<PathBuf> {
    let value = env::var_os(name)?;
    if value.is_empty() {
        return None;
    }
    Some(PathBuf::from(value))
}

/// 返回符合规范的 `$XDG_RUNTIME_DIR`；目录必须存在、属于当前用户且权限为 0700。
pub fn runtime_dir() -> Option<PathBuf> {
    let path = absolute_path(env::var_os("XDG_RUNTIME_DIR").as_deref())?;
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.file_type().is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let uid = unsafe { libc::geteuid() };
        if metadata.uid() != uid || (metadata.mode() & 0o777) != 0o700 {
            return None;
        }
    }
    Some(path)
}

fn resolve(env_name: &str, default_suffix: &str) -> PathBuf {
    let xdg = env::var_os(env_name);
    let home = env::var_os("HOME");
    resolve_base(
        xdg.as_deref(),
        home.as_deref(),
        default_suffix,
        &fallback_root(),
    )
}

fn resolve_base(
    xdg: Option<&OsStr>,
    home: Option<&OsStr>,
    default_suffix: &str,
    fallback: &Path,
) -> PathBuf {
    if let Some(path) = absolute_path(xdg) {
        return path;
    }
    if let Some(home) = absolute_path(home) {
        return home.join(default_suffix);
    }
    fallback.join(default_suffix)
}

fn absolute_path(value: Option<&OsStr>) -> Option<PathBuf> {
    let value = value?;
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

fn fallback_root() -> PathBuf {
    let mut root = env::temp_dir();
    if !root.is_absolute() {
        root = PathBuf::from("/tmp");
    }
    #[cfg(unix)]
    {
        let uid = unsafe { libc::geteuid() };
        root.join(format!("mocchi-{uid}"))
    }
    #[cfg(not(unix))]
    {
        root.join("mocchi")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_xdg_path_wins() {
        assert_eq!(
            resolve_base(
                Some(OsStr::new("/custom/config")),
                Some(OsStr::new("/home/alice")),
                ".config",
                Path::new("/tmp/fallback")
            ),
            PathBuf::from("/custom/config")
        );
    }

    #[test]
    fn empty_or_relative_xdg_path_uses_home_default() {
        for value in [
            Some(OsStr::new("")),
            Some(OsStr::new("relative/config")),
            None,
        ] {
            assert_eq!(
                resolve_base(
                    value,
                    Some(OsStr::new("/home/alice")),
                    ".config",
                    Path::new("/tmp/fallback")
                ),
                PathBuf::from("/home/alice/.config")
            );
        }
    }

    #[test]
    fn invalid_home_uses_absolute_fallback() {
        let fallback = resolve_base(
            Some(OsStr::new("relative/cache")),
            Some(OsStr::new("relative/home")),
            ".cache",
            Path::new("/tmp/fallback"),
        );
        assert_eq!(fallback, PathBuf::from("/tmp/fallback/.cache"));
        assert!(fallback.is_absolute());
    }
}
