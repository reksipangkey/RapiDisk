use crate::core::config::config_dir;
use crate::core::disk_temp::{DiskTempHealth, DiskTempStatus};
use crate::core::drives::DriveInfo;
use crate::core::format::{format_local_clock, format_local_datetime_with_secs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Batas penyimpanan rolling: maks. 24 jam & maks. 2.000 sampel per disk fisik (< 150 KB).
pub const MAX_TEMP_LOG_AGE_SECS: u64 = 24 * 60 * 60;
pub const MAX_SAMPLES_PER_DISK: usize = 2_000;
/// Ambang lonjakan suhu cepat dalam 1 menit (+8 °C).
pub const THERMAL_SPIKE_THRESHOLD_C: i16 = 8;
pub const THERMAL_SPIKE_WINDOW_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TempSample {
    pub ts_secs: u64,
    pub temp_c: i16,
    /// 0 = Normal, 1 = Warm, 2 = Hot
    pub health: u8,
}

impl TempSample {
    pub fn health_enum(self) -> DiskTempHealth {
        match self.health {
            1 => DiskTempHealth::Warm,
            2 => DiskTempHealth::Hot,
            _ => DiskTempHealth::Normal,
        }
    }

    pub fn health_to_u8(h: DiskTempHealth) -> u8 {
        match h {
            DiskTempHealth::Normal => 0,
            DiskTempHealth::Warm => 1,
            DiskTempHealth::Hot => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiskTempSeries {
    pub disk_key: String,
    pub physical_disk_number: Option<u32>,
    #[serde(default)]
    pub letters: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub bus_type: Option<String>,
    #[serde(default)]
    pub warning_c: Option<i16>,
    #[serde(default)]
    pub critical_c: Option<i16>,
    #[serde(default)]
    pub samples: Vec<TempSample>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiskTempStats {
    pub current_c: i16,
    pub min_c: i16,
    pub avg_c: f32,
    pub max_c: i16,
    pub peak_ts_secs: u64,
    pub delta_1m: Option<i16>,
    pub sample_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThermalSpikeAlert {
    pub disk_key: String,
    pub physical_disk_number: Option<u32>,
    pub letters: Vec<String>,
    pub model: Option<String>,
    pub from_c: i16,
    pub to_c: i16,
    pub delta_c: i16,
}

impl DiskTempSeries {
    pub fn display_name(&self) -> String {
        let drvs = if self.letters.is_empty() {
            self.disk_key.clone()
        } else {
            self.letters.join(", ")
        };
        if let Some(model) = &self.model {
            format!("{drvs} — {model}")
        } else {
            format!("{drvs} ({})", self.disk_key)
        }
    }

    pub fn short_label(&self) -> String {
        if self.letters.is_empty() {
            self.disk_key.clone()
        } else {
            self.letters.join("/")
        }
    }

    /// Memotong sampel lebih tua dari 24 jam serta menjaga kapasitas <= `MAX_SAMPLES_PER_DISK`.
    pub fn prune(&mut self, now_secs: u64) {
        let cutoff = now_secs.saturating_sub(MAX_TEMP_LOG_AGE_SECS);
        if self
            .samples
            .first()
            .map(|s| s.ts_secs < cutoff)
            .unwrap_or(false)
        {
            self.samples.retain(|s| s.ts_secs >= cutoff);
        }
        if self.samples.len() > MAX_SAMPLES_PER_DISK {
            let drop_n = self.samples.len() - MAX_SAMPLES_PER_DISK;
            self.samples.drain(0..drop_n);
        }
    }

    /// Mengembalikan perubahan suhu (`sekarang - awal_jendela`) dalam `window_secs` terakhir.
    pub fn delta_in_window(&self, window_secs: u64, now_secs: u64) -> Option<i16> {
        let latest = self.samples.last()?;
        if self.samples.len() < 2 {
            return None;
        }
        let cutoff = now_secs.saturating_sub(window_secs);
        // Cari sampel paling awal di dalam jendela waktu (minimal berbeda sampel dari latest)
        let baseline = self
            .samples
            .iter()
            .take(self.samples.len() - 1)
            .find(|s| s.ts_secs >= cutoff)?;
        Some(latest.temp_c - baseline.temp_c)
    }

    /// Menghitung statistik Min / Rata-rata / Maks / Delta 1 mnt dalam rentang `window_secs` (`None` = seluruh data).
    pub fn stats_for_window(
        &self,
        window_secs: Option<u64>,
        now_secs: u64,
    ) -> Option<DiskTempStats> {
        let cutoff = window_secs.map(|w| now_secs.saturating_sub(w)).unwrap_or(0);
        let slice_start = self
            .samples
            .partition_point(|s| s.ts_secs < cutoff);
        let slice = &self.samples[slice_start..];
        let first = slice.first()?;
        let latest = slice.last()?;

        let mut min_c = first.temp_c;
        let mut max_c = first.temp_c;
        let mut peak_ts_secs = first.ts_secs;
        let mut sum: i64 = 0;

        for s in slice {
            if s.temp_c < min_c {
                min_c = s.temp_c;
            }
            if s.temp_c >= max_c {
                max_c = s.temp_c;
                peak_ts_secs = s.ts_secs;
            }
            sum += s.temp_c as i64;
        }

        Some(DiskTempStats {
            current_c: latest.temp_c,
            min_c,
            avg_c: sum as f32 / slice.len() as f32,
            max_c,
            peak_ts_secs,
            delta_1m: self.delta_in_window(THERMAL_SPIKE_WINDOW_SECS, now_secs),
            sample_count: slice.len(),
        })
    }

    /// Mengembalikan maksimum kenaikan suhu (dari titik terendah dalam `THERMAL_SPIKE_WINDOW_SECS` terakhir ke suhu terkini).
    fn check_rapid_spike(&self, now_secs: u64) -> Option<ThermalSpikeAlert> {
        let latest = self.samples.last()?;
        if self.samples.len() < 2 {
            return None;
        }
        let cutoff = now_secs.saturating_sub(THERMAL_SPIKE_WINDOW_SECS);
        let mut min_recent = i16::MAX;
        for s in self.samples.iter().take(self.samples.len() - 1) {
            if s.ts_secs >= cutoff && s.temp_c < min_recent {
                min_recent = s.temp_c;
            }
        }
        if min_recent == i16::MAX {
            return None;
        }
        let delta = latest.temp_c - min_recent;
        if delta >= THERMAL_SPIKE_THRESHOLD_C {
            Some(ThermalSpikeAlert {
                disk_key: self.disk_key.clone(),
                physical_disk_number: self.physical_disk_number,
                letters: self.letters.clone(),
                model: self.model.clone(),
                from_c: min_recent,
                to_c: latest.temp_c,
                delta_c: delta,
            })
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempLogStore {
    #[serde(default)]
    pub series: Vec<DiskTempSeries>,
}

impl TempLogStore {
    /// Mencatat pembacaan suhu terkini dari seluruh `drives`, mengelompokkan partisi yang berada
    /// pada satu disk fisik (`PhysicalDriveN`), dan mengembalikan peringatan lonjakan suhu cepat.
    pub fn record_snapshot(
        &mut self,
        drives: &[DriveInfo],
        now_secs: u64,
    ) -> Vec<ThermalSpikeAlert> {
        // Deduplikasi per disk fisik agar partisi D: & E: pada PhysicalDrive0 tercatat 1 seri rapi
        struct DiskObs {
            phys_num: Option<u32>,
            letters: Vec<String>,
            model: Option<String>,
            bus_type: Option<String>,
            temp_c: i16,
            health: DiskTempHealth,
            warn_c: Option<i16>,
            crit_c: Option<i16>,
        }

        let mut grouped: BTreeMap<String, DiskObs> = BTreeMap::new();
        for drv in drives {
            let DiskTempStatus::Available(reading) = &drv.hardware.temp else {
                continue;
            };
            let key = match drv.hardware.physical_disk_number {
                Some(n) => format!("PhysicalDrive{n}"),
                None => format!("Drive_{}", drv.letter.trim_end_matches(':')),
            };
            let entry = grouped.entry(key).or_insert_with(|| DiskObs {
                phys_num: drv.hardware.physical_disk_number,
                letters: Vec::new(),
                model: drv.hardware.model.clone(),
                bus_type: drv.hardware.bus_type.clone(),
                temp_c: reading.temp_c,
                health: reading.health,
                warn_c: reading.warning_c,
                crit_c: reading.critical_c,
            });
            if !entry.letters.contains(&drv.letter) {
                entry.letters.push(drv.letter.clone());
            }
        }

        let mut spikes = Vec::new();
        for (disk_key, obs) in grouped {
            let sample = TempSample {
                ts_secs: now_secs,
                temp_c: obs.temp_c,
                health: TempSample::health_to_u8(obs.health),
            };

            if let Some(existing) = self.series.iter_mut().find(|s| s.disk_key == disk_key) {
                existing.physical_disk_number = obs.phys_num;
                existing.letters = obs.letters;
                if obs.model.is_some() {
                    existing.model = obs.model;
                }
                if obs.bus_type.is_some() {
                    existing.bus_type = obs.bus_type;
                }
                existing.warning_c = obs.warn_c;
                existing.critical_c = obs.crit_c;

                // Hindari sampel duplikat pada detik yang sama
                if existing
                    .samples
                    .last()
                    .map(|last| last.ts_secs == now_secs)
                    .unwrap_or(false)
                {
                    if let Some(last) = existing.samples.last_mut() {
                        *last = sample;
                    }
                } else {
                    existing.samples.push(sample);
                }
                existing.prune(now_secs);
                if let Some(alert) = existing.check_rapid_spike(now_secs) {
                    spikes.push(alert);
                }
            } else {
                self.series.push(DiskTempSeries {
                    disk_key,
                    physical_disk_number: obs.phys_num,
                    letters: obs.letters,
                    model: obs.model,
                    bus_type: obs.bus_type,
                    warning_c: obs.warn_c,
                    critical_c: obs.crit_c,
                    samples: vec![sample],
                });
            }
        }

        // Urutkan seri berdasarkan nomor PhysicalDrive
        self.series.sort_by(|a, b| {
            a.physical_disk_number
                .unwrap_or(u32::MAX)
                .cmp(&b.physical_disk_number.unwrap_or(u32::MAX))
                .then_with(|| a.disk_key.cmp(&b.disk_key))
        });

        spikes
    }

    pub fn series_for_drive(&self, drv: &DriveInfo) -> Option<&DiskTempSeries> {
        if let Some(num) = drv.hardware.physical_disk_number {
            self.series
                .iter()
                .find(|s| s.physical_disk_number == Some(num))
        } else {
            self.series.iter().find(|s| s.letters.contains(&drv.letter))
        }
    }

    pub fn total_samples(&self) -> usize {
        self.series.iter().map(|s| s.samples.len()).sum()
    }

    pub fn clear(&mut self) {
        self.series.clear();
    }

    /// Mengekspor riwayat suhu ke format CSV standar.
    pub fn format_csv(&self, filter_disk_key: Option<&str>) -> String {
        let mut out = String::from("timestamp,disk,drives,model,bus,temp_c,status\n");
        let mut rows: Vec<(u64, &DiskTempSeries, TempSample)> = Vec::new();
        for s in &self.series {
            if let Some(fk) = filter_disk_key {
                if s.disk_key != fk {
                    continue;
                }
            }
            for &sample in &s.samples {
                rows.push((sample.ts_secs, s, sample));
            }
        }
        rows.sort_by_key(|(ts, s, _)| (*ts, s.disk_key.as_str()));

        for (ts, s, sample) in rows {
            let ts_str = format_unix_timestamp(ts);
            let drives_str = s.letters.join(" ");
            let model_str = s.model.as_deref().unwrap_or("-").replace(',', " ");
            let bus_str = s.bus_type.as_deref().unwrap_or("-");
            let status = sample.health_enum().label();
            out.push_str(&format!(
                "{ts_str},{},{drives_str},{model_str},{bus_str},{},{status}\n",
                s.disk_key, sample.temp_c
            ));
        }
        out
    }

    /// Memformat log ringkas teks biasa untuk tombol "Salin Log".
    pub fn format_plain_log(&self, filter_disk_key: Option<&str>, max_rows: usize) -> String {
        let mut out = String::from("=== RapiDisk — Log Suhu Drive ===\n");
        let mut rows: Vec<(u64, &DiskTempSeries, TempSample)> = Vec::new();
        for s in &self.series {
            if let Some(fk) = filter_disk_key {
                if s.disk_key != fk {
                    continue;
                }
            }
            for &sample in &s.samples {
                rows.push((sample.ts_secs, s, sample));
            }
        }
        // Terbaru lebih dulu
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.disk_key.cmp(&b.1.disk_key)));

        for (ts, s, sample) in rows.into_iter().take(max_rows) {
            out.push_str(&format!(
                "[{}] {} ({}) | {} °C | {}\n",
                format_unix_timestamp(ts),
                s.short_label(),
                s.model.as_deref().unwrap_or(&s.disk_key),
                sample.temp_c,
                sample.health_enum().label()
            ));
        }
        out
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn format_unix_timestamp(ts_secs: u64) -> String {
    if ts_secs == 0 {
        return "-".to_owned();
    }
    format_local_datetime_with_secs(UNIX_EPOCH + Duration::from_secs(ts_secs))
}

/// Mengembalikan jam lokal ringkas `HH:MM:SS` untuk label sumbu X grafik & waktu puncak suhu.
pub fn format_short_clock(ts_secs: u64) -> String {
    if ts_secs == 0 {
        return "-".to_owned();
    }
    format_local_clock(UNIX_EPOCH + Duration::from_secs(ts_secs))
}

pub fn temp_log_file_path() -> PathBuf {
    config_dir().join("temp_log.json")
}

pub fn load_temp_log() -> TempLogStore {
    let path = temp_log_file_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return TempLogStore::default();
    };
    let mut store: TempLogStore = serde_json::from_str(&raw).unwrap_or_default();
    let now = now_unix_secs();
    for s in &mut store.series {
        s.prune(now);
    }
    store.series.retain(|s| !s.samples.is_empty());
    store
}

pub fn save_temp_log(store: &TempLogStore) -> Result<(), String> {
    let path = temp_log_file_path();
    save_temp_log_to_path(store, &path)
}

pub fn save_temp_log_to_path(store: &TempLogStore, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder log suhu: {e}"))?;
    }
    let json = serde_json::to_string(store)
        .map_err(|e| format!("Gagal serialisasi temp_log.json: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("Gagal menulis temp_log sementara: {e}"))?;
    let _ = fs::remove_file(path);
    fs::rename(&tmp, path).map_err(|e| format!("Gagal menyimpan temp_log.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::disk_temp::{DiskHardwareInfo, DiskTempReading, DiskTempSource};
    use crate::core::drives::DriveHealth;

    fn dummy_drive(letter: &str, phys: u32, model: &str, temp_c: i16, health: DiskTempHealth) -> DriveInfo {
        DriveInfo {
            letter: letter.to_owned(),
            root_path: PathBuf::from(format!(r"{letter}\")),
            label: "Disk".to_owned(),
            filesystem: "NTFS".to_owned(),
            is_removable: false,
            total_bytes: 1000,
            free_bytes: 500,
            used_bytes: 500,
            used_percent: 50.0,
            free_percent: 50.0,
            health: DriveHealth::Healthy,
            hardware: DiskHardwareInfo {
                physical_disk_number: Some(phys),
                model: Some(model.to_owned()),
                bus_type: Some("NVMe".to_owned()),
                temp: DiskTempStatus::Available(DiskTempReading {
                    temp_c,
                    warning_c: Some(70),
                    critical_c: Some(80),
                    health,
                    source: DiskTempSource::StorageProperty,
                    extra_sensors: Vec::new(),
                }),
            },
        }
    }

    #[test]
    fn test_temp_log_dedup_physical_disk_and_stats() {
        let mut store = TempLogStore::default();
        let t0 = 1_750_000_000u64;

        // D: & E: di PhysicalDrive0 harus bergabung menjadi 1 seri
        let d0 = vec![
            dummy_drive("D:", 0, "Seagate 250GB", 34, DiskTempHealth::Normal),
            dummy_drive("E:", 0, "Seagate 250GB", 34, DiskTempHealth::Normal),
            dummy_drive("C:", 1, "ADATA NVMe", 40, DiskTempHealth::Normal),
        ];
        assert!(store.record_snapshot(&d0, t0).is_empty());
        assert_eq!(store.series.len(), 2);
        assert_eq!(store.series[0].letters, vec!["D:", "E:"]);

        let d1 = vec![
            dummy_drive("D:", 0, "Seagate 250GB", 38, DiskTempHealth::Normal),
            dummy_drive("C:", 1, "ADATA NVMe", 45, DiskTempHealth::Normal),
        ];
        store.record_snapshot(&d1, t0 + 10);

        let d2 = vec![
            dummy_drive("D:", 0, "Seagate 250GB", 36, DiskTempHealth::Normal),
            dummy_drive("C:", 1, "ADATA NVMe", 42, DiskTempHealth::Normal),
        ];
        store.record_snapshot(&d2, t0 + 20);

        let stats_c = store.series[1]
            .stats_for_window(Some(900), t0 + 20)
            .unwrap();
        assert_eq!(stats_c.current_c, 42);
        assert_eq!(stats_c.min_c, 40);
        assert_eq!(stats_c.max_c, 45);
        assert_eq!(stats_c.peak_ts_secs, t0 + 10);
        assert_eq!(stats_c.delta_1m, Some(2));
        assert_eq!(stats_c.sample_count, 3);
    }

    #[test]
    fn test_temp_log_spike_detection_and_window_delta() {
        let mut store = TempLogStore::default();
        let t0 = 1_750_000_000u64;

        let s1 = store.record_snapshot(
            &[dummy_drive("C:", 1, "NVMe", 40, DiskTempHealth::Normal)],
            t0,
        );
        assert!(s1.is_empty());

        // Naik +5 °C (< 8 °C) -> belum spike
        let s2 = store.record_snapshot(
            &[dummy_drive("C:", 1, "NVMe", 45, DiskTempHealth::Normal)],
            t0 + 20,
        );
        assert!(s2.is_empty());

        // Naik ke 49 °C (+9 °C dari 40 °C dalam 40 dtk) -> picu ThermalSpikeAlert!
        let s3 = store.record_snapshot(
            &[dummy_drive("C:", 1, "NVMe", 49, DiskTempHealth::Warm)],
            t0 + 40,
        );
        assert_eq!(s3.len(), 1);
        assert_eq!(s3[0].from_c, 40);
        assert_eq!(s3[0].to_c, 49);
        assert_eq!(s3[0].delta_c, 9);
    }

    #[test]
    fn test_temp_log_pruning_24h_and_2000_cap() {
        let mut series = DiskTempSeries {
            disk_key: "PhysicalDrive1".to_owned(),
            physical_disk_number: Some(1),
            letters: vec!["C:".to_owned()],
            model: None,
            bus_type: None,
            warning_c: None,
            critical_c: None,
            samples: Vec::new(),
        };
        let now = 2_000_000_000u64;
        // 1 sampel lama (> 24 jam)
        series.samples.push(TempSample {
            ts_secs: now - MAX_TEMP_LOG_AGE_SECS - 100,
            temp_c: 30,
            health: 0,
        });
        // 2.050 sampel baru
        for i in 0..2_050u64 {
            series.samples.push(TempSample {
                ts_secs: now - 2_050 + i,
                temp_c: 40,
                health: 0,
            });
        }
        series.prune(now);
        assert_eq!(series.samples.len(), MAX_SAMPLES_PER_DISK);
        assert!(series.samples[0].ts_secs >= now - MAX_TEMP_LOG_AGE_SECS);
    }

    #[test]
    fn test_temp_log_csv_and_json_roundtrip() {
        let mut store = TempLogStore::default();
        let t0 = 1_750_000_000u64;
        store.record_snapshot(
            &[dummy_drive("F:", 2, "PNY, CS2140", 43, DiskTempHealth::Normal)],
            t0,
        );

        let csv = store.format_csv(None);
        assert!(csv.starts_with("timestamp,disk,drives,model,bus,temp_c,status\n"));
        assert!(csv.contains("PhysicalDrive2,F:,PNY  CS2140,NVMe,43,Normal"));
        assert!(!csv.contains("UTC"));

        let clk = format_short_clock(t0);
        assert_eq!(clk.len(), 8);
        assert_eq!(clk.chars().filter(|&c| c == ':').count(), 2);
        assert!(!clk.contains("UTC"));

        let tmp_file = std::env::temp_dir().join(format!("rapidisk_temp_log_test_{t0}.json"));
        save_temp_log_to_path(&store, &tmp_file).unwrap();
        let loaded: TempLogStore =
            serde_json::from_str(&fs::read_to_string(&tmp_file).unwrap()).unwrap();
        assert_eq!(loaded, store);
        let _ = fs::remove_file(&tmp_file);
    }
}
