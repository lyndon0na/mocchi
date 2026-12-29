//! 系统钥匙串里的秘密存储。
//!
//! Bangumi 与 PikPak 的会话都只写入系统钥匙串（Secret Service / KWallet），
//! 钥匙串不可用时直接失败，不回退到明文文件。

pub const KEYRING_SERVICE: &str = "io.github.lyndon0na.Mocchi";

pub trait SecretStore: Send {
    fn load(&self) -> Result<Option<String>, String>;
    fn save(&self, secret: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

pub struct KeyringStore {
    service: String,
    username: String,
}

impl KeyringStore {
    pub fn new(username: impl Into<String>) -> Self {
        Self {
            service: KEYRING_SERVICE.to_owned(),
            username: username.into(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, &self.username)
            .map_err(|error| format!("系统钥匙串不可用：{error}"))
    }
}

impl SecretStore for KeyringStore {
    fn load(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("读取系统钥匙串失败：{error}")),
        }
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        self.entry()?
            .set_password(secret)
            .map_err(|error| format!("写入系统钥匙串失败：{error}"))
    }

    fn clear(&self) -> Result<(), String> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("清理系统钥匙串失败：{error}")),
        }
    }
}

#[cfg(test)]
#[derive(Clone, Default)]
pub struct MemoryStore {
    value: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

#[cfg(test)]
impl MemoryStore {
    pub fn with_secret(secret: &str) -> Self {
        Self {
            value: std::sync::Arc::new(std::sync::Mutex::new(Some(secret.to_owned()))),
        }
    }

    pub fn value(&self) -> Option<String> {
        self.value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn load(&self) -> Result<Option<String>, String> {
        Ok(self.value())
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        *self
            .value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(secret.to_owned());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        *self
            .value
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        assert!(store.load().expect("load").is_none());
        store.save("secret").expect("save");
        assert_eq!(store.load().expect("load").as_deref(), Some("secret"));
        store.clear().expect("clear");
        assert!(store.load().expect("load").is_none());
    }
}
