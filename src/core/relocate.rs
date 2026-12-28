use crate::core::cleaner::{file_size_on_disk, send_paths_to_recycle_bin};
use crate::core::drives::DriveInfo;
use crate::core::safety::{check_delete_safety, is_reparse_point, normalize_windows_path};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevToolKind {
    Npm,
    Pnpm,
}

impl DevToolKind {
    pub fn label(self) -> &'static str {
        match self {
            DevToolKind::Npm => "npm",
            DevToolKind::Pnpm => "pnpm",
        }
    }

    pub fn config_preview(self, dest: &str) -> String {
        let trimmed = dest.trim();
        match self {
            DevToolKind::Npm => format!("npm config set cache \"{trimmed}\""),
            DevToolKind::Pnpm => format!("pnpm config set store-dir \"{trimmed}\""),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RelocationOverview {
    pub npm_available: bool,
    pub npm_current_path: Option<String>,
    pub npm_size_bytes: u64,
    pub pnpm_available: bool,
    pub pnpm_current_path: Option<String>,
    pub pnpm_size_bytes: u64,
    pub adobe_cache_path: PathBuf,
    pub adobe_cache_bytes: u64,
    pub drivefs_cache_path: PathBuf,
    pub drivefs_cache_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct RelocateResult {
    pub tool: DevToolKind,
    pub new_path: String,
    pub verified_value: String,
    pub cleaned_old_bytes: u64,
    pub notes: Vec<String>,
}

/// Menyarankan drive tujuan paling lega selain `C:` (mis. `F:\DevCache\...`).
pub fn suggest_dev_cache_dir(drives: &[DriveInfo], leaf: &str) -> String {
    let best_drive = drives
        .iter()
        .filter(|d| !d.is_removable && !d.letter.eq_ignore_ascii_case("C:"))
        .max_by_key(|d| d.free_bytes);

    if let Some(drv) = best_drive {
        format!(r"{}\DevCache\{leaf}", drv.letter)
    } else {
        format!(r"F:\DevCache\{leaf}")
    }
}

/// Memindai konfigurasi saat ini & ukuran cache untuk `npm`, `pnpm`, `Adobe Media Cache`, dan `Google DriveFS`.
pub fn inspect_relocation_overview() -> RelocationOverview {
    let local_app = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
    let roaming_app = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));

    // 1. npm
    let npm_cfg = run_cmd_capture("npm.cmd", &["config", "get", "cache"])
        .or_else(|| run_cmd_capture("npm", &["config", "get", "cache"]));
    let npm_available = npm_cfg.is_some();
    let npm_current_path = npm_cfg.filter(|s| !s.is_empty() && s != "undefined");
    let npm_size_bytes = npm_current_path
        .as_deref()
        .map(Path::new)
        .map(dir_physical_size)
        .unwrap_or(0);

    // 2. pnpm
    let pnpm_cfg = run_cmd_capture("pnpm.cmd", &["store", "path"])
        .or_else(|| run_cmd_capture("pnpm", &["store", "path"]))
        .or_else(|| run_cmd_capture("pnpm.cmd", &["config", "get", "store-dir"]));
    let pnpm_available = pnpm_cfg.is_some();
    let pnpm_current_path = pnpm_cfg.filter(|s| !s.is_empty() && s != "undefined");
    let pnpm_size_bytes = pnpm_current_path
        .as_deref()
        .map(Path::new)
        .map(dir_physical_size)
        .unwrap_or(0);

    // 3. Adobe Media Cache
    let adobe_common = roaming_app.join(r"Adobe\Common");
    let adobe_subpaths = [
        adobe_common.join("Media Cache"),
        adobe_common.join("Media Cache Files"),
        adobe_common.join("Peak Files"),
    ];
    let adobe_cache_bytes: u64 = adobe_subpaths.iter().map(|p| dir_physical_size(p)).sum();

    // 4. Google DriveFS
    let drivefs_cache_path = local_app.join(r"Google\DriveFS");
    let drivefs_cache_bytes = dir_physical_size(&drivefs_cache_path);

    RelocationOverview {
        npm_available,
        npm_current_path,
        npm_size_bytes,
        pnpm_available,
        pnpm_current_path,
        pnpm_size_bytes,
        adobe_cache_path: adobe_common,
        adobe_cache_bytes,
        drivefs_cache_path,
        drivefs_cache_bytes,
    }
}

/// Menjalankan Auto-Relokasi Aman untuk `npm` atau `pnpm`:
/// 1. Membuat folder tujuan
/// 2. Menjalankan `npm config set cache` / `pnpm config set store-dir`
/// 3. Memverifikasi hasil konfigurasi
/// 4. Opsional: memindahkan cache lama di `C:` ke Recycle Bin melalui guardrail `safety`
pub fn execute_dev_relocation(
    tool: DevToolKind,
    dest_dir: &Path,
    old_path_opt: Option<&Path>,
    clean_old_cache: bool,
    whitelist: &[PathBuf],
) -> Result<RelocateResult, String> {
    let dest_str = dest_dir.display().to_string();
    if dest_str.trim().is_empty() {
        return Err("Folder tujuan relokasi tidak boleh kosong.".to_owned());
    }
    if is_reparse_point(dest_dir) {
        return Err("Folder tujuan tidak boleh berupa junction/symlink.".to_owned());
    }

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Gagal membuat folder tujuan {}: {e}", dest_dir.display()))?;

    let (bin_cmd, set_args, get_args): (&str, [&str; 4], [&str; 3]) = match tool {
        DevToolKind::Npm => (
            "npm.cmd",
            ["config", "set", "cache", dest_str.as_str()],
            ["config", "get", "cache"],
        ),
        DevToolKind::Pnpm => (
            "pnpm.cmd",
            ["config", "set", "store-dir", dest_str.as_str()],
            ["config", "get", "store-dir"],
        ),
    };

    let mut notes = Vec::new();
    let set_ok = run_cmd_capture(bin_cmd, &set_args)
        .or_else(|| run_cmd_capture(tool.label(), &set_args));
    if set_ok.is_none() {
        return Err(format!(
            "Gagal menjalankan perintah konfigurasi {}. Pastikan `{}` terpasang di PATH.",
            tool.label(),
            tool.label()
        ));
    }
    notes.push(format!("Menjalankan: {}", tool.config_preview(&dest_str)));

    // Verifikasi ulang konfigurasi yang baru diterapkan
    let verified = run_cmd_capture(bin_cmd, &get_args)
        .or_else(|| run_cmd_capture(tool.label(), &get_args))
        .unwrap_or_default();

    let norm_dest = normalize_windows_path(dest_dir);
    let norm_verified = normalize_windows_path(Path::new(verified.trim()));
    if norm_verified != norm_dest {
        return Err(format!(
            "Verifikasi konfigurasi {} tidak cocok (diharapkan '{}', terbaca '{}'). Cache lama tidak disentuh.",
            tool.label(),
            dest_dir.display(),
            verified.trim()
        ));
    }
    notes.push(format!("Terverifikasi aktif di: {}", verified.trim()));

    let mut cleaned_old_bytes = 0u64;
    if clean_old_cache {
        if let Some(old_path) = old_path_opt {
            let norm_old = normalize_windows_path(old_path);
            if old_path.exists()
                && norm_old != norm_dest
                && norm_old.starts_with("c:\\")
                && check_delete_safety(old_path, whitelist).is_allowed()
            {
                let old_size = dir_physical_size(old_path);
                if old_size > 0 && send_paths_to_recycle_bin(&[old_path]).is_ok() {
                    cleaned_old_bytes = old_size;
                    notes.push(format!(
                        "Cache lama di {} dipindahkan ke Recycle Bin.",
                        old_path.display()
                    ));
                }
            }
        }
    }

    Ok(RelocateResult {
        tool,
        new_path: dest_str,
        verified_value: verified,
        cleaned_old_bytes,
        notes,
    })
}

fn run_cmd_capture(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn dir_physical_size(root: &Path) -> u64 {
    if !root.exists() || is_reparse_point(root) {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(curr) = stack.pop() {
        if is_reparse_point(&curr) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&curr) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_reparse_point(&p) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                total = total.saturating_add(file_size_on_disk(&p, meta.len()));
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::drives::DriveHealth;

    #[test]
    fn test_suggest_dev_cache_picks_largest_non_c_drive() {
        let drives = vec![
            DriveInfo {
                letter: "C:".to_owned(),
                root_path: PathBuf::from(r"C:\"),
                label: "Windows".to_owned(),
                filesystem: "NTFS".to_owned(),
                is_removable: false,
                total_bytes: 500,
                free_bytes: 50,
                used_bytes: 450,
                used_percent: 90.0,
                free_percent: 10.0,
                health: DriveHealth::Critical,
                hardware: Default::default(),
            },
            DriveInfo {
                letter: "D:".to_owned(),
                root_path: PathBuf::from(r"D:\"),
                label: "Data".to_owned(),
                filesystem: "NTFS".to_owned(),
                is_removable: false,
                total_bytes: 1000,
                free_bytes: 200,
                used_bytes: 800,
                used_percent: 80.0,
                free_percent: 20.0,
                health: DriveHealth::Warning,
                hardware: Default::default(),
            },
            DriveInfo {
                letter: "F:".to_owned(),
                root_path: PathBuf::from(r"F:\"),
                label: "Storage".to_owned(),
                filesystem: "NTFS".to_owned(),
                is_removable: false,
                total_bytes: 2000,
                free_bytes: 1500,
                used_bytes: 500,
                used_percent: 25.0,
                free_percent: 75.0,
                health: DriveHealth::Healthy,
                hardware: Default::default(),
            },
        ];

        assert_eq!(
            suggest_dev_cache_dir(&drives, "npm-cache"),
            r"F:\DevCache\npm-cache"
        );
        assert_eq!(
            DevToolKind::Npm.config_preview(r"F:\DevCache\npm-cache"),
            r#"npm config set cache "F:\DevCache\npm-cache""#
        );
        assert_eq!(
            DevToolKind::Pnpm.config_preview(r"F:\DevCache\pnpm-store"),
            r#"pnpm config set store-dir "F:\DevCache\pnpm-store""#
        );
    }
}
