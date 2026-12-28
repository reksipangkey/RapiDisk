use crate::core::safety::normalize_windows_path;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomTargetConfig {
    pub id: String,
    pub name: String,
    pub path: String,
}

fn default_auto_check_updates() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RapiDiskConfig {
    #[serde(default)]
    pub custom_targets: Vec<CustomTargetConfig>,
    #[serde(default)]
    pub whitelist: Vec<String>,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
}

impl Default for RapiDiskConfig {
    fn default() -> Self {
        Self {
            custom_targets: Vec::new(),
            whitelist: Vec::new(),
            auto_check_updates: true,
            skipped_update_version: None,
        }
    }
}

impl RapiDiskConfig {
    pub fn whitelist_paths(&self) -> Vec<PathBuf> {
        self.whitelist.iter().map(PathBuf::from).collect()
    }

    pub fn add_custom_target(&mut self, name: String, path: PathBuf) -> Result<(), String> {
        let norm = normalize_windows_path(&path);
        if self
            .custom_targets
            .iter()
            .any(|t| normalize_windows_path(Path::new(&t.path)) == norm)
        {
            return Err("Folder target kustom ini sudah ada di daftar.".to_owned());
        }

        let clean_name = if name.trim().is_empty() {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        } else {
            name.trim().to_owned()
        };

        let id = format!(
            "custom_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        self.custom_targets.push(CustomTargetConfig {
            id,
            name: clean_name,
            path: path.display().to_string(),
        });
        Ok(())
    }

    pub fn remove_custom_target(&mut self, id: &str) {
        self.custom_targets.retain(|t| t.id != id);
    }

    pub fn add_whitelist(&mut self, path: PathBuf) -> Result<(), String> {
        let norm = normalize_windows_path(&path);
        if norm.is_empty() {
            return Err("Path whitelist tidak boleh kosong.".to_owned());
        }
        if self
            .whitelist
            .iter()
            .any(|w| normalize_windows_path(Path::new(w)) == norm)
        {
            return Err("Path tersebut sudah ada di daftar Whitelist.".to_owned());
        }
        self.whitelist.push(path.display().to_string());
        Ok(())
    }

    pub fn remove_whitelist(&mut self, index: usize) {
        if index < self.whitelist.len() {
            self.whitelist.remove(index);
        }
    }
}

/// Direktori konfigurasi `%APPDATA%\RapiDisk`.
pub fn config_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("RapiDisk")
    } else {
        PathBuf::from(".").join("RapiDisk")
    }
}

/// Path file konfigurasi `%APPDATA%\RapiDisk\config.json`.
pub fn config_file_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load_config() -> RapiDiskConfig {
    load_config_from(&config_file_path())
}

pub fn save_config(cfg: &RapiDiskConfig) -> Result<(), String> {
    save_config_to(cfg, &config_file_path())
}

pub fn load_config_from(path: &Path) -> RapiDiskConfig {
    let Ok(content) = fs::read_to_string(path) else {
        return RapiDiskConfig::default();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

pub fn save_config_to(cfg: &RapiDiskConfig, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder konfigurasi: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Gagal serialisasi config.json: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Gagal menyimpan config.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_config_roundtrip_and_dedup() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("rapidisk_cfg_{nanos}.json"));

        let mut cfg = RapiDiskConfig::default();
        cfg.add_custom_target(
            "Cache Render".to_owned(),
            PathBuf::from(r"D:\RenderCache"),
        )
        .unwrap();
        assert!(cfg
            .add_custom_target("Duplikat".to_owned(), PathBuf::from(r"d:\rendercache\"))
            .is_err());

        cfg.add_whitelist(PathBuf::from(r"C:\Users\User\AppData\Local\Temp\Keep"))
            .unwrap();
        assert!(cfg
            .add_whitelist(PathBuf::from(r"c:\users\user\appdata\local\temp\keep"))
            .is_err());

        save_config_to(&cfg, &path).unwrap();
        let loaded = load_config_from(&path);
        assert_eq!(loaded, cfg);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_config_defaults_and_update_prefs_roundtrip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("rapidisk_cfg_upd_{nanos}.json"));

        // JSON format lama tanpa field update -> auto_check_updates default true
        fs::write(&path, r#"{"custom_targets":[],"whitelist":[]}"#).unwrap();
        let legacy = load_config_from(&path);
        assert!(legacy.auto_check_updates);
        assert_eq!(legacy.skipped_update_version, None);

        let mut updated = legacy;
        updated.auto_check_updates = false;
        updated.skipped_update_version = Some("1.5.0".to_owned());
        save_config_to(&updated, &path).unwrap();

        let reloaded = load_config_from(&path);
        assert!(!reloaded.auto_check_updates);
        assert_eq!(reloaded.skipped_update_version.as_deref(), Some("1.5.0"));

        let _ = fs::remove_file(&path);
    }
}
