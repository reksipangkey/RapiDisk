use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/reksipangkey/RapiDisk/releases/latest";
pub const GITHUB_RELEASES_PAGE: &str = "https://github.com/reksipangkey/RapiDisk/releases/latest";
const GITHUB_RAW_CHANGELOG_BASE: &str = "https://raw.githubusercontent.com/reksipangkey/RapiDisk";
const BUNDLED_CHANGELOG: &str = include_str!("../../CHANGELOG.md");

/// Mengembalikan versi aplikasi saat ini dari `Cargo.toml` (mis. `"1.4.0"`).
pub fn current_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Mem-parse string versi SemVer (`"v1.5.0"`, `"1.4.2-beta.1"`, dll.) menjadi `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Bernilai `true` apabila `latest` secara ketat lebih baru daripada `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub published_at: String,
    pub release_notes: String,
    pub changelog_highlights: Vec<String>,
    pub installer_name: Option<String>,
    pub installer_url: Option<String>,
    pub installer_size: u64,
    pub checksums_url: Option<String>,
}

/// Kategori subbagian Keep-a-Changelog untuk pewarnaan badge di UI modal pembaruan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangelogKind {
    Added,
    Changed,
    Fixed,
    Security,
    Removed,
    Other,
}

impl ChangelogKind {
    pub fn from_heading(heading: &str) -> Self {
        let lower = heading.trim().to_ascii_lowercase();
        if lower.contains("ditambahkan") || lower.contains("added") || lower.contains("baru") {
            ChangelogKind::Added
        } else if lower.contains("diubah") || lower.contains("changed") || lower.contains("peningkatan") {
            ChangelogKind::Changed
        } else if lower.contains("diperbaiki") || lower.contains("fixed") || lower.contains("perbaikan") {
            ChangelogKind::Fixed
        } else if lower.contains("keamanan") || lower.contains("security") {
            ChangelogKind::Security
        } else if lower.contains("dihapus") || lower.contains("removed") {
            ChangelogKind::Removed
        } else {
            ChangelogKind::Other
        }
    }
}

/// Satu baris item changelog yang sudah dibersihkan dari sintaks Markdown mentah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogBullet {
    pub indent: u8,
    pub lead: Option<String>,
    pub text: String,
}

/// Kelompok item di bawah satu subbagian (`### Ditambahkan`, `### Diperbaiki`, dll.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogGroup {
    pub heading: String,
    pub kind: ChangelogKind,
    pub items: Vec<ChangelogBullet>,
}

/// Satu blok versi di dalam changelog (mis. `v1.8.0` • `2027-01-02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogVersionBlock {
    pub version_label: Option<String>,
    pub date: Option<String>,
    pub groups: Vec<ChangelogGroup>,
}

/// Membersihkan sintaks Markdown inline sederhana (`**teks**`, `*teks*`, `` `kode` ``, `[teks](url)`).
fn strip_inline_markdown(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    // Ubah link markdown `[label](url)` menjadi `label`
    while let Some(open_b) = s.find('[') {
        let Some(close_b_rel) = s[open_b + 1..].find("](") else {
            break;
        };
        let close_b = open_b + 1 + close_b_rel;
        let Some(close_p_rel) = s[close_b + 2..].find(')') else {
            break;
        };
        let close_p = close_b + 2 + close_p_rel;
        let label = s[open_b + 1..close_b].to_owned();
        s.replace_range(open_b..=close_p, &label);
    }
    s = s.replace("**", "").replace('`', "");
    // Bersihkan `*kata*` italic tanpa menghapus karakter bintang berdiri sendiri
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '*' {
            let prev_space = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
            let next_non_space = i + 1 < chars.len() && !chars[i + 1].is_whitespace();
            if prev_space && next_non_space {
                if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '*') {
                    let end = i + 1 + end_rel;
                    for &c in &chars[i + 1..end] {
                        out.push(c);
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim().to_owned()
}

/// Memisahkan judul tebal di awal bullet (`**Judul:** isi...`) menjadi `(Some("Judul"), "isi...")`.
fn parse_bullet_text(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("**") {
        if let Some(end_bold) = rest.find("**") {
            let bold_raw = rest[..end_bold].trim();
            let after = rest[end_bold + 2..].trim();
            let clean_lead = strip_inline_markdown(bold_raw)
                .trim_end_matches(':')
                .trim()
                .to_owned();
            let clean_after = strip_inline_markdown(after.trim_start_matches(':').trim());
            if !clean_lead.is_empty() {
                return (Some(clean_lead), clean_after);
            }
        }
    }
    (None, strip_inline_markdown(trimmed))
}

/// Mem-parse heading versi Keep-a-Changelog (`## [1.7.0] - 2027-01-02` atau `## v1.7.0`).
fn parse_version_heading(line: &str) -> Option<(String, Option<String>)> {
    let rest = line.trim().strip_prefix("## ")?.trim();
    if let Some(after_open) = rest.strip_prefix('[') {
        let close = after_open.find(']')?;
        let ver = after_open[..close].trim().to_owned();
        let tail = after_open[close + 1..].trim();
        let date = tail
            .strip_prefix('-')
            .or_else(|| tail.strip_prefix('—'))
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty());
        return Some((ver, date));
    }
    if parse_semver(rest.split_whitespace().next().unwrap_or("")).is_some() {
        let mut parts = rest.splitn(2, ['-', '—']);
        let ver = parts.next().unwrap_or("").trim().to_owned();
        let date = parts
            .next()
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty());
        return Some((ver, date));
    }
    None
}

/// Mem-parse Markdown changelog/release notes menjadi blok terstruktur untuk dirender rapi di UI.
pub fn parse_changelog_markdown(markdown: &str) -> Vec<ChangelogVersionBlock> {
    let mut blocks: Vec<ChangelogVersionBlock> = Vec::new();
    let mut cur_block = ChangelogVersionBlock {
        version_label: None,
        date: None,
        groups: Vec::new(),
    };
    let mut cur_group: Option<ChangelogGroup> = None;

    let flush_group = |block: &mut ChangelogVersionBlock, group: &mut Option<ChangelogGroup>| {
        if let Some(g) = group.take() {
            if !g.items.is_empty() {
                block.groups.push(g);
            }
        }
    };

    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "---" {
            continue;
        }
        // Abaikan link referensi di bagian bawah Keep-a-Changelog (`[1.7.0]: https://...`)
        if trimmed.starts_with('[') && trimmed.contains("]: http") {
            continue;
        }
        if let Some((ver, date)) = parse_version_heading(trimmed) {
            flush_group(&mut cur_block, &mut cur_group);
            if !cur_block.groups.is_empty() {
                blocks.push(cur_block);
            }
            let ver_display = if ver.eq_ignore_ascii_case("unreleased") {
                "Unreleased".to_owned()
            } else if ver.starts_with('v') || ver.starts_with('V') {
                ver
            } else {
                format!("v{ver}")
            };
            cur_block = ChangelogVersionBlock {
                version_label: Some(ver_display),
                date,
                groups: Vec::new(),
            };
            continue;
        }
        if let Some(sub) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("## ")) {
            flush_group(&mut cur_block, &mut cur_group);
            let clean_h = strip_inline_markdown(sub);
            cur_group = Some(ChangelogGroup {
                kind: ChangelogKind::from_heading(&clean_h),
                heading: clean_h,
                items: Vec::new(),
            });
            continue;
        }
        if trimmed.starts_with("# ") {
            continue;
        }

        let leading_spaces = line.chars().take_while(|&c| c == ' ' || c == '\t').count();
        let bullet_body = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "));

        if let Some(body) = bullet_body {
            let indent = if leading_spaces >= 2 { 1 } else { 0 };
            let (lead, text) = parse_bullet_text(body);
            if lead.is_none() && text.is_empty() {
                continue;
            }
            let group = cur_group.get_or_insert_with(|| ChangelogGroup {
                heading: "Ringkasan Perubahan".to_owned(),
                kind: ChangelogKind::Other,
                items: Vec::new(),
            });
            group.items.push(ChangelogBullet { indent, lead, text });
        } else {
            let clean = strip_inline_markdown(trimmed);
            if !clean.is_empty() {
                let group = cur_group.get_or_insert_with(|| ChangelogGroup {
                    heading: "Catatan Rilis".to_owned(),
                    kind: ChangelogKind::Other,
                    items: Vec::new(),
                });
                group.items.push(ChangelogBullet {
                    indent: 0,
                    lead: None,
                    text: clean,
                });
            }
        }
    }

    flush_group(&mut cur_block, &mut cur_group);
    if !cur_block.groups.is_empty() {
        blocks.push(cur_block);
    }
    blocks
}

/// Mengekstrak bagian-bagian `CHANGELOG.md` untuk seluruh versi `current_ver < v <= target_ver`
/// (atau tepat `target_ver` bila sudah terpasang).
pub fn extract_changelog_for_upgrade(
    changelog_md: &str,
    current_ver: &str,
    target_ver: &str,
) -> Option<String> {
    let cur_sem = parse_semver(current_ver);
    let tgt_sem = parse_semver(target_ver)?;

    let mut sections: Vec<(String, String)> = Vec::new();
    let mut active_ver: Option<String> = None;
    let mut active_buf = String::new();

    for line in changelog_md.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.contains("]: http") {
            break;
        }
        if let Some((ver, _date)) = parse_version_heading(trimmed) {
            if let Some(prev_v) = active_ver.take() {
                let cleaned = active_buf.trim().to_owned();
                if !cleaned.is_empty() {
                    sections.push((prev_v, cleaned));
                }
                active_buf.clear();
            }
            active_ver = Some(ver);
            active_buf.push_str(trimmed);
            active_buf.push('\n');
        } else if active_ver.is_some() {
            if trimmed == "---" {
                continue;
            }
            active_buf.push_str(line);
            active_buf.push('\n');
        }
    }
    if let Some(prev_v) = active_ver.take() {
        let cleaned = active_buf.trim().to_owned();
        if !cleaned.is_empty() {
            sections.push((prev_v, cleaned));
        }
    }

    let mut matched: Vec<String> = Vec::new();
    for (ver, content) in &sections {
        let Some(v_sem) = parse_semver(ver) else {
            continue;
        };
        let in_range = match cur_sem {
            Some(c) if tgt_sem > c => v_sem > c && v_sem <= tgt_sem,
            _ => v_sem == tgt_sem,
        };
        if in_range {
            matched.push(content.clone());
        }
    }

    if matched.is_empty() {
        // Fallback: ambil tepat target_ver apabila ada
        for (ver, content) in &sections {
            if parse_semver(ver) == Some(tgt_sem) {
                matched.push(content.clone());
                break;
            }
        }
    }

    if matched.is_empty() {
        None
    } else {
        Some(matched.join("\n\n"))
    }
}

/// Mengambil maksimal `max_items` sorotan singkat (1 baris per poin) dari Markdown changelog
/// untuk ditampilkan pada banner notifikasi update dan floating Toast.
pub fn extract_changelog_highlights(markdown: &str, max_items: usize) -> Vec<String> {
    let blocks = parse_changelog_markdown(markdown);
    let mut out = Vec::new();
    for block in blocks {
        for group in block.groups {
            for item in group.items {
                if item.indent > 0 {
                    continue;
                }
                let candidate = match &item.lead {
                    Some(lead) if !lead.is_empty() => lead.clone(),
                    _ => {
                        let first_clause = item.text.split(['.', '—']).next().unwrap_or(&item.text);
                        first_clause.trim().to_owned()
                    }
                };
                if candidate.is_empty() || out.contains(&candidate) {
                    continue;
                }
                out.push(candidate);
                if out.len() >= max_items {
                    return out;
                }
            }
        }
    }
    out
}

/// Mengembalikan catatan changelog untuk versi yang sedang terpasang dari `CHANGELOG.md` bawaan.
pub fn current_version_changelog() -> String {
    let ver = current_app_version();
    extract_changelog_for_upgrade(BUNDLED_CHANGELOG, ver, ver)
        .unwrap_or_else(|| "Catatan perubahan versi ini tersedia di berkas CHANGELOG.md.".to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum UpdateDownloadPhase {
    FetchingChecksums = 0,
    Downloading = 1,
    Verifying = 2,
    Done = 3,
}

impl UpdateDownloadPhase {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => UpdateDownloadPhase::FetchingChecksums,
            1 => UpdateDownloadPhase::Downloading,
            2 => UpdateDownloadPhase::Verifying,
            _ => UpdateDownloadPhase::Done,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UpdateDownloadPhase::FetchingChecksums => "Mengunduh SHA256SUMS.txt...",
            UpdateDownloadPhase::Downloading => "Mengunduh installer RapiDisk...",
            UpdateDownloadPhase::Verifying => "Memverifikasi integritas SHA-256...",
            UpdateDownloadPhase::Done => "Terverifikasi — meluncurkan installer...",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpdateDownloadSnapshot {
    pub phase: UpdateDownloadPhase,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub is_cancelled: bool,
}

#[derive(Clone)]
pub struct UpdateDownloadProgress {
    phase: Arc<AtomicU8>,
    bytes_downloaded: Arc<AtomicU64>,
    total_bytes: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
}

impl UpdateDownloadProgress {
    pub fn new(expected_total: u64) -> Self {
        Self {
            phase: Arc::new(AtomicU8::new(UpdateDownloadPhase::FetchingChecksums as u8)),
            bytes_downloaded: Arc::new(AtomicU64::new(0)),
            total_bytes: Arc::new(AtomicU64::new(expected_total)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_phase(&self, phase: UpdateDownloadPhase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> UpdateDownloadSnapshot {
        UpdateDownloadSnapshot {
            phase: UpdateDownloadPhase::from_u8(self.phase.load(Ordering::Relaxed)),
            bytes_downloaded: self.bytes_downloaded.load(Ordering::Relaxed),
            total_bytes: self.total_bytes.load(Ordering::Relaxed),
            is_cancelled: self.cancelled.load(Ordering::Relaxed),
        }
    }
}

/// Mem-parse JSON respons endpoint GitHub `/releases/latest`.
pub fn parse_github_release_json(bytes: &[u8]) -> Result<ReleaseInfo, String> {
    let val: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Gagal mem-parse JSON rilis: {e}"))?;

    let tag_name = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Respons rilis tidak memiliki tag_name.".to_owned())?
        .trim()
        .to_owned();
    let version = tag_name.trim_start_matches(['v', 'V']).to_owned();

    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(GITHUB_RELEASES_PAGE)
        .to_owned();

    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(|s| s.get(..10).unwrap_or(s).to_owned())
        .unwrap_or_else(|| "-".to_owned());

    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Pembaruan terbaru RapiDisk tersedia di GitHub Releases.".to_owned());

    let mut installer_name = None;
    let mut installer_url = None;
    let mut installer_size = 0u64;
    let mut checksums_url = None;

    if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let Some(name) = asset.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(dl_url) = asset.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if lower.ends_with("setup-x64.exe") || (lower.contains("setup") && lower.ends_with(".exe")) {
                installer_name = Some(name.to_owned());
                installer_url = Some(dl_url.to_owned());
                installer_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            } else if lower == "sha256sums.txt" {
                checksums_url = Some(dl_url.to_owned());
            }
        }
    }

    let changelog_highlights = extract_changelog_highlights(&release_notes, 3);

    Ok(ReleaseInfo {
        tag_name,
        version,
        html_url,
        published_at,
        release_notes,
        changelog_highlights,
        installer_name,
        installer_url,
        installer_size,
        checksums_url,
    })
}

/// Mengekstrak hash SHA-256 64-karakter hex untuk `filename` dari isi `SHA256SUMS.txt`.
pub fn find_expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    let target_lower = filename.trim().to_ascii_lowercase();
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let rest = parts.next()?;
        let clean_name = rest.trim_start_matches('*').to_ascii_lowercase();
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && clean_name == target_lower
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Mengecek rilis terbaru RapiDisk di GitHub Releases.
/// Mengembalikan `Ok(Some(info))` jika versi lebih baru tersedia, atau `Ok(None)` jika sudah terbaru.
/// Otomatis memperkaya `release_notes` dengan bagian resmi dari `CHANGELOG.md` pada tag rilis terkait.
pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let body = winhttp_get_bytes(GITHUB_LATEST_RELEASE_API, 5_000, true)?;
    let mut info = parse_github_release_json(&body)?;
    if is_newer_version(current_app_version(), &info.version) {
        // Coba ambil CHANGELOG.md resmi dari tag rilis agar pengguna selalu melihat daftar perubahan
        // lengkap (termasuk seluruh versi antara versi saat ini dan versi terbaru).
        let raw_changelog_url = format!(
            "{}/{}/CHANGELOG.md",
            GITHUB_RAW_CHANGELOG_BASE, info.tag_name
        );
        if let Ok(cl_bytes) = winhttp_get_bytes(&raw_changelog_url, 5_000, false) {
            let cl_text = String::from_utf8_lossy(&cl_bytes);
            if let Some(extracted) =
                extract_changelog_for_upgrade(&cl_text, current_app_version(), &info.version)
            {
                info.changelog_highlights = extract_changelog_highlights(&extracted, 3);
                info.release_notes = extracted;
            }
        }
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

/// Mengunduh installer resmi ke `%TEMP%\RapiDisk-Update\`, memverifikasi SHA-256 terhadap `SHA256SUMS.txt`,
/// dan mengembalikan path lokal installer yang siap dijalankan.
pub fn download_and_verify_installer(
    release: &ReleaseInfo,
    progress: &UpdateDownloadProgress,
) -> Result<PathBuf, String> {
    let installer_url = release
        .installer_url
        .as_deref()
        .ok_or_else(|| "Rilis ini tidak menyertakan berkas installer setup-x64.exe.".to_owned())?;
    let installer_name = release
        .installer_name
        .as_deref()
        .unwrap_or("RapiDisk-setup-x64.exe");

    // 1. Unduh & parse SHA256SUMS.txt bila tersedia di rilis
    progress.set_phase(UpdateDownloadPhase::FetchingChecksums);
    let expected_sha256 = if let Some(sums_url) = release.checksums_url.as_deref() {
        if progress.is_cancelled() {
            return Err("Unduhan dibatalkan oleh pengguna.".to_owned());
        }
        let sums_bytes = winhttp_get_bytes(sums_url, 10_000, false)
            .map_err(|e| format!("Gagal mengunduh SHA256SUMS.txt: {e}"))?;
        let sums_text = String::from_utf8_lossy(&sums_bytes);
        let hash = find_expected_sha256(&sums_text, installer_name).ok_or_else(|| {
            format!("Entri SHA-256 untuk {installer_name} tidak ditemukan di SHA256SUMS.txt.")
        })?;
        Some(hash)
    } else {
        None
    };

    // 2. Siapkan folder unduhan sementara
    let update_dir = std::env::temp_dir().join("RapiDisk-Update");
    fs::create_dir_all(&update_dir)
        .map_err(|e| format!("Gagal membuat folder unduhan sementara: {e}"))?;
    let dest_path = update_dir.join(installer_name);
    let part_path = update_dir.join(format!("{installer_name}.part"));
    let _ = fs::remove_file(&part_path);

    // 3. Stream download installer sambil menghitung SHA-256
    progress.set_phase(UpdateDownloadPhase::Downloading);
    let actual_sha256 = match winhttp_download_file(installer_url, &part_path, progress) {
        Ok(hash) => hash,
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    };

    // 4. Verifikasi SHA-256
    progress.set_phase(UpdateDownloadPhase::Verifying);
    if let Some(expected) = expected_sha256 {
        if !actual_sha256.eq_ignore_ascii_case(&expected) {
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "Verifikasi integritas SHA-256 gagal! Berkas unduhan telah dihapus demi keamanan.\nDiharapkan: {expected}\nAktual: {actual_sha256}"
            ));
        }
    }

    let _ = fs::remove_file(&dest_path);
    fs::rename(&part_path, &dest_path)
        .map_err(|e| format!("Gagal menyimpan installer terverifikasi: {e}"))?;

    progress.set_phase(UpdateDownloadPhase::Done);
    Ok(dest_path)
}

/// Meluncurkan installer terverifikasi menggunakan `ShellExecuteW("open")`.
#[cfg(windows)]
pub fn launch_installer(installer_path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if !installer_path.exists() {
        return Err(format!(
            "Installer tidak ditemukan: {}",
            installer_path.display()
        ));
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = installer_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok(())
    } else {
        Err(format!(
            "Gagal meluncurkan installer (kode {}).",
            res as isize
        ))
    }
}

#[cfg(not(windows))]
pub fn launch_installer(_installer_path: &Path) -> Result<(), String> {
    Err("Peluncuran installer hanya didukung pada Windows.".to_owned())
}

/// Membuka URL HTTPS di browser default Windows.
#[cfg(windows)]
pub fn open_url_in_browser(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if !url.starts_with("https://") {
        return Err("Hanya URL HTTPS yang diizinkan.".to_owned());
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok(())
    } else {
        Err(format!("Gagal membuka browser (kode {}).", res as isize))
    }
}

#[cfg(not(windows))]
pub fn open_url_in_browser(_url: &str) -> Result<(), String> {
    Err("Hanya didukung pada Windows.".to_owned())
}

// ============================================================================
// Native WinHTTP Client (winhttp.dll — 0 crate eksternal tambahan)
// ============================================================================

#[cfg(windows)]
mod winhttp_ffi {
    use std::ffi::c_void;

    pub type HINTERNET = *mut c_void;

    pub const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    pub const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    pub const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    pub const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    pub const WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS: u32 = 2;
    pub const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    pub const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    pub const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    pub const INTERNET_SCHEME_HTTPS: i32 = 2;

    #[repr(C)]
    #[allow(non_snake_case)]
    pub struct UrlComponents {
        pub dwStructSize: u32,
        pub lpszScheme: *mut u16,
        pub dwSchemeLength: u32,
        pub nScheme: i32,
        pub lpszHostName: *mut u16,
        pub dwHostNameLength: u32,
        pub nPort: u16,
        pub lpszUserName: *mut u16,
        pub dwUserNameLength: u32,
        pub lpszPassword: *mut u16,
        pub dwPasswordLength: u32,
        pub lpszUrlPath: *mut u16,
        pub dwUrlPathLength: u32,
        pub lpszExtraInfo: *mut u16,
        pub dwExtraInfoLength: u32,
    }

    #[link(name = "winhttp")]
    extern "system" {
        pub fn WinHttpOpen(
            psz_agent: *const u16,
            dw_access_type: u32,
            psz_proxy: *const u16,
            psz_proxy_bypass: *const u16,
            dw_flags: u32,
        ) -> HINTERNET;
        pub fn WinHttpSetTimeouts(
            h_internet: HINTERNET,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
        pub fn WinHttpCrackUrl(
            pwsz_url: *const u16,
            dw_url_length: u32,
            dw_flags: u32,
            lp_url_components: *mut UrlComponents,
        ) -> i32;
        pub fn WinHttpConnect(
            h_session: HINTERNET,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HINTERNET;
        pub fn WinHttpOpenRequest(
            h_connect: HINTERNET,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HINTERNET;
        pub fn WinHttpSetOption(
            h_internet: HINTERNET,
            dw_option: u32,
            lp_buffer: *const c_void,
            dw_buffer_length: u32,
        ) -> i32;
        pub fn WinHttpSendRequest(
            h_request: HINTERNET,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *const c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        pub fn WinHttpReceiveResponse(h_request: HINTERNET, lp_reserved: *mut c_void) -> i32;
        pub fn WinHttpQueryHeaders(
            h_request: HINTERNET,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        pub fn WinHttpReadData(
            h_request: HINTERNET,
            lp_buffer: *mut c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        pub fn WinHttpCloseHandle(h_internet: HINTERNET) -> i32;
    }

    pub struct SafeHandle(pub HINTERNET);

    impl Drop for SafeHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }
}

#[cfg(windows)]
fn open_winhttp_request(
    url: &str,
    timeout_ms: i32,
    github_json_header: bool,
) -> Result<(winhttp_ffi::SafeHandle, winhttp_ffi::SafeHandle, winhttp_ffi::SafeHandle, Option<u64>), String> {
    use std::ffi::c_void;
    use winhttp_ffi::*;

    if !url.starts_with("https://") {
        return Err("Hanya koneksi HTTPS yang diizinkan.".to_owned());
    }

    let url_wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let mut host_buf = vec![0u16; 512];
    let mut path_buf = vec![0u16; 2048];
    let mut extra_buf = vec![0u16; 1024];

    let mut comps: UrlComponents = unsafe { std::mem::zeroed() };
    comps.dwStructSize = std::mem::size_of::<UrlComponents>() as u32;
    comps.lpszHostName = host_buf.as_mut_ptr();
    comps.dwHostNameLength = host_buf.len() as u32;
    comps.lpszUrlPath = path_buf.as_mut_ptr();
    comps.dwUrlPathLength = path_buf.len() as u32;
    comps.lpszExtraInfo = extra_buf.as_mut_ptr();
    comps.dwExtraInfoLength = extra_buf.len() as u32;

    if unsafe { WinHttpCrackUrl(url_wide.as_ptr(), 0, 0, &mut comps) } == 0 {
        return Err("URL rilis tidak valid.".to_owned());
    }
    if comps.nScheme != INTERNET_SCHEME_HTTPS {
        return Err("Skema non-HTTPS ditolak.".to_owned());
    }

    let host_w: Vec<u16> = host_buf[..comps.dwHostNameLength as usize]
        .iter()
        .copied()
        .chain(std::iter::once(0))
        .collect();
    let mut object_w: Vec<u16> = path_buf[..comps.dwUrlPathLength as usize].to_vec();
    if comps.dwExtraInfoLength > 0 {
        object_w.extend_from_slice(&extra_buf[..comps.dwExtraInfoLength as usize]);
    }
    if object_w.is_empty() {
        object_w.push(b'/' as u16);
    }
    object_w.push(0);

    let agent_str = format!("RapiDisk/{}", current_app_version());
    let agent_w: Vec<u16> = agent_str.encode_utf16().chain(std::iter::once(0)).collect();

    let mut h_session = unsafe {
        WinHttpOpen(
            agent_w.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if h_session.is_null() {
        h_session = unsafe {
            WinHttpOpen(
                agent_w.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        };
    }
    if h_session.is_null() {
        return Err("Gagal menginisialisasi sesi WinHTTP.".to_owned());
    }
    let session = SafeHandle(h_session);

    unsafe {
        WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
    }

    let h_connect = unsafe { WinHttpConnect(session.0, host_w.as_ptr(), comps.nPort, 0) };
    if h_connect.is_null() {
        return Err("Gagal terhubung ke server GitHub.".to_owned());
    }
    let connect = SafeHandle(h_connect);

    let verb_w: Vec<u16> = "GET\0".encode_utf16().collect();
    let h_req = unsafe {
        WinHttpOpenRequest(
            connect.0,
            verb_w.as_ptr(),
            object_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if h_req.is_null() {
        return Err("Gagal membuat permintaan HTTPS.".to_owned());
    }
    let req = SafeHandle(h_req);

    // Ikuti redirect GitHub (302 -> objects.githubusercontent.com) secara otomatis
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
    unsafe {
        WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&policy as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }

    let headers_w: Vec<u16> = if github_json_header {
        "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n\0"
            .encode_utf16()
            .collect()
    } else {
        "Accept: */*\r\n\0".encode_utf16().collect()
    };

    let sent = unsafe {
        WinHttpSendRequest(
            req.0,
            headers_w.as_ptr(),
            (headers_w.len() - 1) as u32,
            std::ptr::null(),
            0,
            0,
            0,
        )
    };
    if sent == 0 {
        return Err("Tidak dapat terhubung ke internet atau GitHub sedang tidak terjangkau.".to_owned());
    }

    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } == 0 {
        return Err("Tidak ada respons dari server GitHub (timeout).".to_owned());
    }

    // Periksa HTTP status code
    let mut status_code: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let mut idx: u32 = 0;
    let ok_status = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast::<c_void>(),
            &mut status_len,
            &mut idx,
        )
    };
    if ok_status != 0 && !(200..300).contains(&status_code) {
        return Err(format!("Server mengembalikan HTTP {status_code}."));
    }

    // Ambil Content-Length bila tersedia
    let mut cl_buf = [0u16; 64];
    let mut cl_bytes = (cl_buf.len() * 2) as u32;
    let mut cl_idx: u32 = 0;
    let content_len = if unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_CONTENT_LENGTH,
            std::ptr::null(),
            cl_buf.as_mut_ptr().cast::<c_void>(),
            &mut cl_bytes,
            &mut cl_idx,
        )
    } != 0
    {
        let chars = (cl_bytes as usize) / 2;
        let s = String::from_utf16_lossy(&cl_buf[..chars]);
        s.trim().parse::<u64>().ok()
    } else {
        None
    };

    Ok((session, connect, req, content_len))
}

#[cfg(windows)]
fn winhttp_get_bytes(url: &str, timeout_ms: i32, github_json_header: bool) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;
    use winhttp_ffi::WinHttpReadData;

    let (_session, _connect, req, _cl) = open_winhttp_request(url, timeout_ms, github_json_header)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 16_384];
    const MAX_METADATA_BYTES: usize = 2 * 1024 * 1024;

    loop {
        let mut read_len: u32 = 0;
        let ok = unsafe {
            WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut read_len,
            )
        };
        if ok == 0 {
            return Err("Koneksi terputus saat membaca respons.".to_owned());
        }
        if read_len == 0 {
            break;
        }
        out.extend_from_slice(&buf[..read_len as usize]);
        if out.len() > MAX_METADATA_BYTES {
            return Err("Respons server melebihi batas aman.".to_owned());
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn winhttp_download_file(
    url: &str,
    dest_path: &Path,
    progress: &UpdateDownloadProgress,
) -> Result<String, String> {
    use std::ffi::c_void;
    use winhttp_ffi::WinHttpReadData;

    let (_session, _connect, req, content_len) = open_winhttp_request(url, 30_000, false)?;
    if let Some(cl) = content_len {
        progress.total_bytes.store(cl, Ordering::Relaxed);
    }

    let mut file = File::create(dest_path)
        .map_err(|e| format!("Gagal membuat berkas unduhan: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total_written: u64 = 0;

    loop {
        if progress.is_cancelled() {
            return Err("Unduhan dibatalkan oleh pengguna.".to_owned());
        }
        let mut read_len: u32 = 0;
        let ok = unsafe {
            WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut read_len,
            )
        };
        if ok == 0 {
            return Err("Koneksi terputus saat mengunduh installer.".to_owned());
        }
        if read_len == 0 {
            break;
        }
        let chunk = &buf[..read_len as usize];
        file.write_all(chunk)
            .map_err(|e| format!("Gagal menulis berkas installer: {e}"))?;
        hasher.update(chunk);
        total_written = total_written.saturating_add(read_len as u64);
        progress
            .bytes_downloaded
            .store(total_written, Ordering::Relaxed);
    }

    file.flush()
        .map_err(|e| format!("Gagal menyelesaikan penulisan installer: {e}"))?;
    if total_written == 0 {
        return Err("Berkas installer kosong (0 byte).".to_owned());
    }
    Ok(hasher.finalize_hex())
}

#[cfg(not(windows))]
fn winhttp_get_bytes(_url: &str, _timeout_ms: i32, _github_json_header: bool) -> Result<Vec<u8>, String> {
    Err("Pemeriksaan update WinHTTP hanya didukung pada Windows.".to_owned())
}

#[cfg(not(windows))]
fn winhttp_download_file(
    _url: &str,
    _dest_path: &Path,
    _progress: &UpdateDownloadProgress,
) -> Result<String, String> {
    Err("Pengunduhan WinHTTP hanya didukung pada Windows.".to_owned())
}

// ============================================================================
// Implementasi SHA-256 Pure Rust (FIPS 180-4, tanpa dependensi eksternal)
// ============================================================================

pub struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buffer[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize_bytes(mut self) -> [u8; 32] {
        let total_bits = self.total_bits;
        self.buffer[self.buf_len] = 0x80;
        self.buf_len += 1;

        if self.buf_len > 56 {
            for b in &mut self.buffer[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buffer;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buffer[self.buf_len..56] {
            *b = 0;
        }
        self.buffer[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let final_block = self.buffer;
        self.compress(&final_block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        let digest = self.finalize_bytes();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(hex, "{b:02x}");
        }
        hex
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v1.4.0"), Some((1, 4, 0)));
        assert_eq!(parse_semver("V2.10.3-rc.1"), Some((2, 10, 3)));
        assert_eq!(parse_semver("invalid"), None);

        assert!(is_newer_version("1.4.0", "v1.5.0"));
        assert!(is_newer_version("1.4.0", "v2.0.0"));
        assert!(is_newer_version("1.9.0", "1.10.0"));
        assert!(!is_newer_version("1.4.0", "v1.4.0"));
        assert!(!is_newer_version("1.4.0", "v1.3.9"));
    }

    #[test]
    fn test_sha256_nist_vectors() {
        let h_empty = Sha256::new().finalize_hex();
        assert_eq!(
            h_empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h_abc = Sha256::new();
        h_abc.update(b"abc");
        assert_eq!(
            h_abc.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Multi-block NIST vector (> 64 byte)
        let mut h_long = Sha256::new();
        h_long.update(b"abcdbcdecdefdefgefghfghighijhijk");
        h_long.update(b"ijkljklmklmnlmnomnopnopq");
        assert_eq!(
            h_long.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn test_parse_sha256sums_and_github_release_json() {
        let sample_json = br####"{
            "tag_name": "v1.5.0",
            "html_url": "https://github.com/reksipangkey/RapiDisk/releases/tag/v1.5.0",
            "published_at": "2026-12-28T10:00:00Z",
            "body": "### Ditambahkan\n- In-App Updater otomatis.",
            "assets": [
                {
                    "name": "RapiDisk-v1.5.0-portable-x64.exe",
                    "size": 5200000,
                    "browser_download_url": "https://github.com/reksipangkey/RapiDisk/releases/download/v1.5.0/RapiDisk-v1.5.0-portable-x64.exe"
                },
                {
                    "name": "RapiDisk-v1.5.0-setup-x64.exe",
                    "size": 4300000,
                    "browser_download_url": "https://github.com/reksipangkey/RapiDisk/releases/download/v1.5.0/RapiDisk-v1.5.0-setup-x64.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "size": 190,
                    "browser_download_url": "https://github.com/reksipangkey/RapiDisk/releases/download/v1.5.0/SHA256SUMS.txt"
                }
            ]
        }"####;

        let info = parse_github_release_json(sample_json).unwrap();
        assert_eq!(info.tag_name, "v1.5.0");
        assert_eq!(info.version, "1.5.0");
        assert_eq!(info.published_at, "2026-12-28");
        assert_eq!(
            info.installer_name.as_deref(),
            Some("RapiDisk-v1.5.0-setup-x64.exe")
        );
        assert_eq!(info.installer_size, 4_300_000);
        assert!(info.checksums_url.is_some());

        let sums = "\
            aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  RapiDisk-v1.5.0-portable-x64.exe\n\
            BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB  RapiDisk-v1.5.0-setup-x64.exe\n";
        let found = find_expected_sha256(sums, "RapiDisk-v1.5.0-setup-x64.exe");
        assert_eq!(
            found.as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(find_expected_sha256(sums, "missing.exe"), None);
    }

    #[test]
    fn test_extract_changelog_for_upgrade_and_highlights() {
        let sample_cl = "\
# Changelog

## [Unreleased]

### Ditambahkan
- **Fitur Masa Depan:** Belum dirilis.

---

## [1.8.0] - 2027-01-03

### Ditambahkan
- **Progres Pembersihan Live:** Progress bar ringkas di footer & tombol Batal.
  - Termasuk progres pengosongan Recycle Bin di Tab Pemeliharaan.

### Diperbaiki
- **Zona Waktu Lokal:** Menampilkan jam Windows lokal (`HH:MM:SS`).

---

## [1.7.0] - 2027-01-02

### Ditambahkan
- **Log Suhu Drive:** Grafik tren suhu interaktif lintas tab.

---

## [1.6.0] - 2027-01-01

### Ditambahkan
- **File Duplikat:** Pemindai 3-tahap ultra cepat.

[Unreleased]: https://github.com/reksipangkey/RapiDisk/compare/v1.8.0...HEAD
";

        // Upgrade melompati 1 versi (1.6.0 -> 1.8.0) harus menggabungkan 1.8.0 dan 1.7.0 saja
        let extracted = extract_changelog_for_upgrade(sample_cl, "1.6.0", "1.8.0").unwrap();
        assert!(extracted.contains("## [1.8.0]"));
        assert!(extracted.contains("## [1.7.0]"));
        assert!(!extracted.contains("## [1.6.0]"));
        assert!(!extracted.contains("Unreleased"));

        let blocks = parse_changelog_markdown(&extracted);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].version_label.as_deref(), Some("v1.8.0"));
        assert_eq!(blocks[0].date.as_deref(), Some("2027-01-03"));
        assert_eq!(blocks[0].groups.len(), 2);
        assert_eq!(blocks[0].groups[0].kind, ChangelogKind::Added);
        assert_eq!(
            blocks[0].groups[0].items[0].lead.as_deref(),
            Some("Progres Pembersihan Live")
        );
        assert_eq!(blocks[0].groups[0].items[1].indent, 1);
        assert_eq!(blocks[0].groups[1].kind, ChangelogKind::Fixed);
        assert!(!blocks[0].groups[1].items[0].text.contains('`'));

        let highlights = extract_changelog_highlights(&extracted, 3);
        assert_eq!(
            highlights,
            vec![
                "Progres Pembersihan Live".to_owned(),
                "Zona Waktu Lokal".to_owned(),
                "Log Suhu Drive".to_owned(),
            ]
        );

        // Bundled CHANGELOG.md harus memuat versi saat ini
        let cur = current_version_changelog();
        assert!(cur.contains(current_app_version()));
    }
}
