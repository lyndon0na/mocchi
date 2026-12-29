//! 配置 / 状态目录与 JSON 文件的原子读写。
//!
//! `MOCHI_*_FILE` 优先；偏好设置默认写入 `$XDG_CONFIG_HOME/mocchi`，历史与任务
//! 默认写入 `$XDG_STATE_HOME/mocchi`。XDG 环境变量为空或相对路径时按未设置处理。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;

pub fn state_path(env: &str, file_name: &str) -> PathBuf {
    if let Some(path) = mocchi_xdg::env_path(env) {
        return path;
    }
    state_file(file_name)
}

pub fn config_path(env: &str, file_name: &str) -> PathBuf {
    if let Some(path) = mocchi_xdg::env_path(env) {
        return path;
    }
    let target = mocchi_xdg::config_file(file_name);
    migrate_legacy_state_file(file_name, &target);
    target
}

pub fn cache_path(env: &str, file_name: &str) -> PathBuf {
    if let Some(path) = mocchi_xdg::env_path(env) {
        return path;
    }
    let target = mocchi_xdg::cache_file(file_name);
    migrate_legacy_state_file(file_name, &target);
    target
}

pub fn state_file(file_name: &str) -> PathBuf {
    state_root().join(file_name)
}

pub fn state_root() -> PathBuf {
    mocchi_xdg::state_dir()
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|error| format!("序列化失败：{error}"))?;
    write_bytes_atomic(path, &bytes)
}

pub fn write_json_atomic_pretty<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| format!("序列化失败：{error}"))?;
    write_bytes_atomic(path, &bytes)
}

pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let existed = parent.exists();
    fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
    if !existed {
        set_private_dir(parent);
    }

    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut handle = options.open(&temp)?;
        handle.write_all(bytes)?;
        drop(handle);
        fs::rename(&temp, path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(format!("写入文件失败：{error}"));
    }
    Ok(())
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn migrate_legacy_state_file(file_name: &str, target: &Path) {
    let legacy = mocchi_xdg::state_file(file_name);
    let _ = migrate_file(&legacy, target);
}

fn migrate_file(from: &Path, to: &Path) -> bool {
    if to.exists() || !from.is_file() {
        return false;
    }
    if let Some(parent) = to.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    if fs::rename(from, to).is_ok() {
        return true;
    }
    if fs::copy(from, to).is_err() {
        return false;
    }
    let _ = fs::remove_file(from);
    true
}

#[cfg(unix)]
fn set_private_dir(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn set_private_dir(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_json_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("state.json");
        write_json_atomic(&path, &serde_json::json!({ "version": 1, "value": 3 })).expect("write");
        let value: serde_json::Value = read_json(&path).expect("read");
        assert_eq!(value["value"], 3);
    }

    #[test]
    fn empty_env_override_is_ignored() {
        let path = state_path("", "unused.json");
        assert!(path.ends_with("mocchi/unused.json"));
    }

    #[test]
    fn migrates_legacy_state_file_without_overwriting_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let legacy = dir.path().join("state").join("prefs.json");
        let target = dir.path().join("config").join("prefs.json");
        fs::create_dir_all(legacy.parent().expect("legacy parent")).expect("legacy dir");
        fs::write(&legacy, b"legacy").expect("legacy write");

        assert!(migrate_file(&legacy, &target));
        assert!(!legacy.exists());
        assert_eq!(fs::read(&target).expect("target read"), b"legacy");

        fs::write(&legacy, b"new legacy").expect("legacy write");
        fs::write(&target, b"existing").expect("target write");
        assert!(!migrate_file(&legacy, &target));
        assert_eq!(fs::read(&target).expect("target read"), b"existing");
    }

    #[cfg(unix)]
    #[test]
    fn existing_directory_permissions_are_not_tightened() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let shared = dir.path().join("shared");
        fs::create_dir(&shared).expect("dir");
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).expect("chmod");
        write_json_atomic(&shared.join("state.json"), &serde_json::json!({})).expect("write");
        let mode = fs::metadata(&shared)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }
}
