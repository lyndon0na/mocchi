use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct Cached<T> {
    pub data: T,
    pub fresh: bool,
    /// 条目写入缓存距今的秒数，供调用方判断旧数据是否还值得先展示。
    pub age_secs: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    cached_at: u64,
    data: T,
}

pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new() -> Self {
        let root = std::env::var_os("ANI_CACHE_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("XDG_CACHE_HOME")
                    .map(PathBuf::from)
                    .map(|path| path.join("ani-qt").join("bangumi").join("v1"))
            })
            .or_else(|| {
                std::env::var_os("HOME").map(PathBuf::from).map(|path| {
                    path.join(".cache")
                        .join("ani-qt")
                        .join("bangumi")
                        .join("v1")
                })
            })
            .unwrap_or_else(|| PathBuf::from(".ani-qt-cache"));
        Self { root }
    }

    #[cfg(test)]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn load<T: DeserializeOwned>(&self, key: &str, ttl: Duration) -> Option<Cached<T>> {
        let path = self.path_for(key);
        let bytes = fs::read(path).ok()?;
        let envelope: Envelope<T> = serde_json::from_slice(&bytes).ok()?;
        if envelope.version != CACHE_VERSION {
            return None;
        }
        let age_secs = now_secs().saturating_sub(envelope.cached_at);
        Some(Cached {
            data: envelope.data,
            fresh: age_secs < ttl.as_secs(),
            age_secs,
        })
    }

    pub fn store<T: Serialize>(&self, key: &str, data: &T) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|error| format!("创建缓存目录失败：{error}"))?;
        set_dir_permissions(&self.root);

        let envelope = Envelope {
            version: CACHE_VERSION,
            cached_at: now_secs(),
            data,
        };
        let bytes =
            serde_json::to_vec(&envelope).map_err(|error| format!("序列化缓存失败：{error}"))?;
        let path = self.path_for(key);
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temp, bytes).map_err(|error| format!("写入缓存失败：{error}"))?;
        set_file_permissions(&temp);
        fs::rename(&temp, &path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("提交缓存失败：{error}")
        })
    }

    pub fn remove(&self, key: &str) -> Result<(), String> {
        let path = self.path_for(key);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("清理缓存失败：{error}")),
        }
    }

    /// 按已脱敏的 key 前缀批量删除，用于清理某个账号的全部条目快照。
    pub fn remove_prefix(&self, prefix: &str) -> Result<(), String> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("清理缓存失败：{error}")),
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(prefix) {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    fn path_for(&self, key: &str) -> PathBuf {
        let safe: String = key
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        self.root.join(format!("{safe}.json"))
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(unix)]
fn set_dir_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn set_dir_permissions(_path: &Path) {}

#[cfg(unix)]
fn set_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_file_permissions(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Sample {
        value: String,
    }

    #[test]
    fn fresh_cache_is_returned_and_stale_cache_is_marked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                "subject-1",
                &Sample {
                    value: "x".to_owned(),
                },
            )
            .expect("store");

        let fresh = cache
            .load::<Sample>("subject-1", Duration::from_secs(60))
            .expect("fresh");
        assert!(fresh.fresh);
        assert_eq!(fresh.data.value, "x");

        let stale = cache
            .load::<Sample>("subject-1", Duration::from_millis(0))
            .expect("stale");
        assert!(!stale.fresh);
    }

    #[test]
    fn corrupt_cache_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        fs::write(cache.root().join("broken.json"), b"{not json").expect("write");
        assert!(cache
            .load::<Sample>("broken", Duration::from_secs(60))
            .is_none());
    }

    #[test]
    fn unsafe_key_is_sanitized() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                "../a/b",
                &Sample {
                    value: "x".to_owned(),
                },
            )
            .expect("store");
        let names: Vec<_> = fs::read_dir(cache.root())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(names.len(), 1);
        assert!(names[0].to_string_lossy().ends_with("a_b.json"));
        assert!(!cache.root().parent().unwrap().join("a").exists());
    }

    #[test]
    fn remove_clears_cached_entry_and_ignores_missing_keys() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = Cache::at(dir.path());
        cache
            .store(
                "session",
                &Sample {
                    value: "x".to_owned(),
                },
            )
            .expect("store");
        cache.remove("session").expect("remove");
        assert!(cache
            .load::<Sample>("session", Duration::from_secs(60))
            .is_none());
        cache.remove("session").expect("remove missing");
    }
}
