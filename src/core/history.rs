use crate::core::config::config_dir;
use crate::core::format::{format_bytes, format_count, format_system_time};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY_ENTRIES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryKind {
    DryRun,
    CleanRecycleBin,
    CleanPermanent,
    AnalyzerDelete,
    DuplicateDelete,
    Relocate,
    Maintenance,
    FastCopy,
}

impl HistoryKind {
    pub const ALL: [HistoryKind; 8] = [
        HistoryKind::DryRun,
        HistoryKind::CleanRecycleBin,
        HistoryKind::CleanPermanent,
        HistoryKind::AnalyzerDelete,
        HistoryKind::DuplicateDelete,
        HistoryKind::Relocate,
        HistoryKind::Maintenance,
        HistoryKind::FastCopy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HistoryKind::DryRun => "Dry-Run",
            HistoryKind::CleanRecycleBin => "Recycle Bin",
            HistoryKind::CleanPermanent => "Permanen",
            HistoryKind::AnalyzerDelete => "Hapus Analyzer",
            HistoryKind::DuplicateDelete => "Hapus Duplikat",
            HistoryKind::Relocate => "Relokasi",
            HistoryKind::Maintenance => "Pemeliharaan",
            HistoryKind::FastCopy => "Salin Cepat",
        }
    }

    /// Apakah jenis aksi ini benar-benar membebaskan ruang (bukan simulasi).
    pub fn counts_towards_reclaimed(self) -> bool {
        matches!(
            self,
            HistoryKind::CleanRecycleBin
                | HistoryKind::CleanPermanent
                | HistoryKind::AnalyzerDelete
                | HistoryKind::DuplicateDelete
                | HistoryKind::Relocate
                | HistoryKind::Maintenance
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: u64,
    pub timestamp: String,
    pub kind: HistoryKind,
    pub title: String,
    pub summary: String,
    pub reclaimed_bytes: u64,
    pub files_affected: u64,
    pub skipped_locked: u64,
    #[serde(default)]
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryStore {
    #[serde(default)]
    pub entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    /// Menambahkan catatan baru di urutan paling atas (terbaru lebih dulu).
    pub fn record(
        &mut self,
        kind: HistoryKind,
        title: impl Into<String>,
        summary: impl Into<String>,
        reclaimed_bytes: u64,
        files_affected: u64,
        skipped_locked: u64,
        details: Vec<String>,
    ) {
        let now = SystemTime::now();
        let id = now
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
            .wrapping_add(self.entries.len() as u64);

        self.entries.insert(
            0,
            HistoryEntry {
                id,
                timestamp: format_system_time(now),
                kind,
                title: title.into(),
                summary: summary.into(),
                reclaimed_bytes,
                files_affected,
                skipped_locked,
                details,
            },
        );
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            self.entries.truncate(MAX_HISTORY_ENTRIES);
        }
    }

    /// Total kumulatif ruang yang pernah dihemat (tidak menghitung sesi Dry-Run).
    pub fn total_reclaimed_bytes(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.kind.counts_towards_reclaimed())
            .map(|e| e.reclaimed_bytes)
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    /// Total kumulatif berkas yang pernah dibersihkan (tidak menghitung Dry-Run).
    pub fn total_files_cleaned(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.kind.counts_towards_reclaimed())
            .map(|e| e.files_affected)
            .fold(0u64, |acc, v| acc.saturating_add(v))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Memformat log aktivitas (terfilter opsional) ke teks polos untuk tombol "Salin Log".
    pub fn format_plain_log(&self, filter: Option<HistoryKind>) -> String {
        let mut lines = Vec::new();
        lines.push("=== RapiDisk — Riwayat & Log Aktivitas ===".to_owned());
        lines.push(format!(
            "Total Kumulatif Dihemat: {} ({} berkas)",
            format_bytes(self.total_reclaimed_bytes()),
            format_count(self.total_files_cleaned())
        ));
        lines.push(String::new());

        for entry in self
            .entries
            .iter()
            .filter(|e| filter.map(|f| f == e.kind).unwrap_or(true))
        {
            lines.push(format!(
                "[{}] [{}] {} — {} | Ruang: {} | File: {} | Terkunci: {}",
                entry.timestamp,
                entry.kind.label(),
                entry.title,
                entry.summary,
                format_bytes(entry.reclaimed_bytes),
                format_count(entry.files_affected),
                format_count(entry.skipped_locked)
            ));
            for d in &entry.details {
                lines.push(format!("    - {d}"));
            }
        }
        lines.join("\n")
    }
}

/// Path file riwayat `%APPDATA%\RapiDisk\history.json`.
pub fn history_file_path() -> PathBuf {
    config_dir().join("history.json")
}

pub fn load_history() -> HistoryStore {
    load_history_from(&history_file_path())
}

pub fn save_history(store: &HistoryStore) -> Result<(), String> {
    save_history_to(store, &history_file_path())
}

pub fn load_history_from(path: &Path) -> HistoryStore {
    let Ok(raw) = fs::read_to_string(path) else {
        return HistoryStore::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_history_to(store: &HistoryStore, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder riwayat: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store)
        .map_err(|e| format!("Gagal serialisasi history.json: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Gagal menyimpan history.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_history_reclaimed_excludes_dry_run_and_roundtrips() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("rapidisk_hist_{nanos}.json"));

        let mut store = HistoryStore::default();
        store.record(
            HistoryKind::DryRun,
            "Simulasi",
            "Tidak menghapus",
            5_000_000,
            100,
            0,
            vec![],
        );
        store.record(
            HistoryKind::CleanRecycleBin,
            "Bersih Aman",
            "Ke Recycle Bin",
            2_000_000,
            40,
            2,
            vec!["Sample locked".to_owned()],
        );
        store.record(
            HistoryKind::AnalyzerDelete,
            "Hapus video.mp4",
            "Dari Analisis Disk",
            1_000_000,
            1,
            0,
            vec![],
        );

        assert_eq!(store.total_reclaimed_bytes(), 3_000_000);
        assert_eq!(store.total_files_cleaned(), 41);

        save_history_to(&store, &path).unwrap();
        let loaded = load_history_from(&path);
        assert_eq!(loaded, store);

        let log_txt = loaded.format_plain_log(Some(HistoryKind::CleanRecycleBin));
        assert!(log_txt.contains("Bersih Aman"));
        assert!(!log_txt.contains("Hapus video.mp4"));

        let _ = fs::remove_file(&path);
    }
}
