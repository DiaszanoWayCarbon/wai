//! Extension secrets in the OS credential store: service `wai`, account `<ext-id>/<key>`.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

const NO_STORE: &str = "No credential store on this system";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Store {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    Os,
    Memory,
    Missing,
}

/// The values are never logged; each is read from the store once per run, then cached, a
/// refusal (locked, access denied) included.
pub struct Secrets {
    store: Store,
    /// `<ext>/<key>` → its value, `None` when the store has none.
    cache: Mutex<HashMap<String, Option<String>>>,
}

impl Secrets {
    /// The Keychain (macOS) or Credential Manager (Windows); `missing()` elsewhere or when the
    /// store does not answer.
    pub fn os() -> Self {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let probe = keyring::Entry::new("wai", "wai/probe").and_then(|e| e.get_password());
            if matches!(probe, Ok(_) | Err(keyring::Error::NoEntry)) {
                return Self::with(Store::Os);
            }
        }
        Self::missing()
    }

    /// For tests and previews: kept in memory only.
    pub fn memory() -> Self {
        Self::with(Store::Memory)
    }

    pub fn missing() -> Self {
        Self::with(Store::Missing)
    }

    fn with(store: Store) -> Self {
        Self {
            store,
            cache: Mutex::default(),
        }
    }

    pub fn available(&self) -> bool {
        self.store != Store::Missing
    }

    pub fn get(&self, ext: &str, key: &str) -> Option<String> {
        let account = format!("{ext}/{key}");
        self.cached(&account, || {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            if self.store == Store::Os {
                let read = keyring::Entry::new("wai", &account).and_then(|e| e.get_password());
                return match read {
                    Ok(value) => Ok(Some(value)),
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(_) => Err(()),
                };
            }
            Ok(None)
        })
    }

    /// `account`'s value from the cache, else from `read` (`Err`: the store would not say).
    fn cached(
        &self,
        account: &str,
        read: impl FnOnce() -> Result<Option<String>, ()>,
    ) -> Option<String> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = cache.get(account) {
            return known.clone();
        }
        // ponytail: a refusal reads as none until the next run or a new paste, never re-asked.
        let value = read().unwrap_or(None);
        cache.insert(account.to_string(), value.clone());
        value
    }

    pub fn set(&self, ext: &str, key: &str, value: &str) -> Result<(), String> {
        let account = format!("{ext}/{key}");
        match self.store {
            Store::Missing => return Err(NO_STORE.into()),
            Store::Memory => {}
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Store::Os => keyring::Entry::new("wai", &account)
                .and_then(|e| e.set_password(value))
                .map_err(|e| e.to_string())?,
        }
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(account, Some(value.to_string()));
        Ok(())
    }

    /// Deleting what is not there is fine.
    pub fn delete(&self, ext: &str, key: &str) -> Result<(), String> {
        let account = format!("{ext}/{key}");
        match self.store {
            Store::Missing => return Err(NO_STORE.into()),
            Store::Memory => {}
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Store::Os => {
                match keyring::Entry::new("wai", &account).and_then(|e| e.delete_credential()) {
                    Ok(()) | Err(keyring::Error::NoEntry) => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(account, None);
        Ok(())
    }
}

/// A pasted secret without the blanks and line breaks around it; `None` when nothing is left.
pub fn clean_secret(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store that would not say (locked, access denied) is not asked again on every read: the
    /// Settings page and each extension's settings read the secret on the main thread.
    #[test]
    fn refused_read_is_asked_once() {
        let s = Secrets::memory();
        let asked = std::cell::Cell::new(0);
        let refuse = || {
            asked.set(asked.get() + 1);
            Err(())
        };
        assert_eq!(s.cached("e/k", refuse), None);
        assert_eq!(s.cached("e/k", refuse), None);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn memory_secrets_roundtrip() {
        let s = Secrets::memory();
        assert!(s.available());
        s.set("x", "token", "s").unwrap();
        assert_eq!(s.get("x", "token").as_deref(), Some("s"));
        s.delete("x", "token").unwrap();
        assert_eq!(s.get("x", "token"), None);
    }

    #[test]
    fn missing_store_refuses() {
        let s = Secrets::missing();
        assert!(!s.available());
        assert!(s.set("x", "token", "s").is_err());
        assert_eq!(s.get("x", "token"), None);
    }

    #[test]
    fn clean_secret_trims() {
        assert_eq!(clean_secret(" ops_x\n").as_deref(), Some("ops_x"));
        assert_eq!(clean_secret("  \n"), None);
    }

    /// Touches the real Keychain / Credential Manager: run by hand.
    #[test]
    #[ignore]
    fn keychain_roundtrip() {
        let s = Secrets::os();
        assert!(s.available());
        s.set("wai-test", "probe", "v").unwrap();
        assert_eq!(s.get("wai-test", "probe").as_deref(), Some("v"));
        s.delete("wai-test", "probe").unwrap();
        assert_eq!(s.get("wai-test", "probe"), None);
    }
}
