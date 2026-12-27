<p align="center"><img src="assets/rapidisk.png" alt="Ikon RapiDisk" width="96"></p>

<h1 align="center">RapiDisk</h1>

<p align="center"><b>Aplikasi desktop Windows ringan berbasis 100% Pure Rust untuk optimasi penyimpanan &amp; analisis disk visual.</b><br>
Pembersihan terkurasi yang aman, Interactive Squarified Treemap, pratinjau foto/video, dan pemeliharaan sistem.<br>
Dikompilasi menjadi 1 file <code>.exe</code> native (&lt; 5 MB) tanpa Node.js, WebView, maupun FFmpeg eksternal.</p>

<p align="center">
  <a href="https://github.com/reksipangkey/RapiDisk/releases/latest"><img src="https://img.shields.io/github/v/release/reksipangkey/RapiDisk?label=latest&style=flat-square" alt="Latest release"></a>
  <a href="https://github.com/reksipangkey/RapiDisk/releases"><img src="https://img.shields.io/github/downloads/reksipangkey/RapiDisk/total?style=flat-square" alt="Total downloads"></a>
  <a href="https://github.com/reksipangkey/RapiDisk/stargazers"><img src="https://img.shields.io/github/stars/reksipangkey/RapiDisk?style=flat-square" alt="Stars"></a>
</p>

<p align="center">
  <a href="https://github.com/reksipangkey/RapiDisk/releases/latest"><b>Download untuk Windows</b></a> &nbsp;·&nbsp;
  <a href="#download"><b>Installer &amp; Portable</b></a> &nbsp;·&nbsp;
  <a href="#preview">Preview</a> &nbsp;·&nbsp;
  <a href="#cara-build-windows-x86_64">Cara Build</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a> &nbsp;·&nbsp;
  <a href="docs/PRD.md">Dokumentasi</a>
</p>

<!-- TODO: Tambahkan gambar hero preview ke assets/preview-home.webp lalu hapus komentar ini
<p align="center"><img src="assets/preview-home.webp" alt="Tampilan utama RapiDisk: Dasbor Drive dan Potensi Optimasi" width="760"></p>
-->

**Di halaman ini:** [Download](#download) · [Preview](#preview) · [Fitur Utama](#fitur-utama-v10) · [Guardrail Keamanan](#guardrail-keamanan) · [Cara Build](#cara-build-windows-x86_64) · [Dokumentasi](#dokumentasi)

---

## Download

| Sistem | Unduh | Catatan |
|---|---|---|
| **Windows 10 / 11** (64-bit) | [**Installer (Setup)**](https://github.com/reksipangkey/RapiDisk/releases/latest) | Disarankan: `RapiDisk-vX.Y.Z-setup-x64.exe`, memasang shortcut Start Menu & Uninstaller otomatis |
| | [**Portable (`.exe`)**](https://github.com/reksipangkey/RapiDisk/releases/latest) | `RapiDisk-vX.Y.Z-portable-x64.exe` (< 5 MB), langsung dijalankan tanpa instalasi |
| | [`SHA256SUMS.txt`](https://github.com/reksipangkey/RapiDisk/releases/latest) | Hash SHA-256 resmi untuk memverifikasi integritas file rilis |

- **Windows SmartScreen:** Saat pertama kali menjalankan installer/portable, Windows SmartScreen mungkin menampilkan peringatan karena binary belum ditandatangani sertifikat berbayar — klik **More info → Run anyway**.
- **Tanpa dependensi tambahan:** Tidak membutuhkan Node.js, WebView2, .NET Runtime, maupun FFmpeg eksternal.
- **Mode Admin (UAC):** Opsional; hanya diminta saat membersihkan kategori **Sistem** atau menjalankan **WinSxS Cleanup (`DISM`)**.

---

## Preview

*Screenshot preview aplikasi akan segera ditambahkan.*

<!-- TODO: Simpan gambar screenshot ke folder assets/ lalu hapus komentar ini untuk mengaktifkan galeri preview.
<p align="center"><img src="assets/preview-overview.webp" alt="Dasbor Drive RapiDisk dengan Donut Gauge dan Hero Card Potensi Optimasi" width="900"><br>
<sub><b>Dasbor Drive</b>: pemantauan ruang disk real-time dan total potensi optimasi</sub></p>

<table>
<tr>
<td width="50%"><img src="assets/shot-cleaner.webp" alt="Pembersih Terkurasi RapiDisk"><br><sub><b>Pembersih Terkurasi</b>: kategori Aman, Browser &amp; Kreatif, hingga Sistem</sub></td>
<td width="50%"><img src="assets/shot-treemap.webp" alt="Analisis Disk Visual Interactive Squarified Treemap"><br><sub><b>Analisis Disk Visual</b>: Squarified Treemap interaktif &amp; sparse-aware</sub></td>
</tr>
<tr>
<td><img src="assets/shot-preview.webp" alt="File Preview dan Modal Lightbox foto serta video"><br><sub><b>File Preview &amp; Lightbox</b>: pratinjau foto, thumbnail &amp; metadata video</sub></td>
<td><img src="assets/shot-maintenance.webp" alt="Pemeliharaan Windows dan Auto-Relokasi Cache"><br><sub><b>Pemeliharaan &amp; Relokasi</b>: WinSxS, Compact OS, serta auto-relokasi cache</sub></td>
</tr>
</table>
-->

---

## Fitur Utama (v1.0)

### 1. Dasbor Drive (*Overview*)
- Pemantauan real-time seluruh drive lokal/USB dengan **Donut Gauge** melingkar (`egui::Painter`) dan indikator kesehatan (**Sehat** ≥ 25%, **Waspada** 15%–24%, **Kritis** < 15%).
- **Hero Card "Potensi Optimasi"** menampilkan potensi ruang siap dibersihkan per kategori (*Aman*, *Browser & Kreatif*, *Sistem*) serta **Total Pernah Dihemat** kumulatif lintas sesi.

### 2. Pembersih Terkurasi (*Curated Cleaner*)
- **Aman (*Safe Quick Clean*):** Adobe Installer Temp, User & Windows Temp, CrashDumps, App Updaters, NVIDIA Shader & Downloader Cache, dan Developer Caches (`npm`, `pnpm`, `pip`, `yarn`, `uv`).
- **Browser & Kreatif:** Adobe Media Cache, cache multi-profil **Chrome / Edge / Brave** (khusus folder cache — *cookies*, *password*, dan *bookmark* tetap aman), serta **Kosongkan & Buka Recycle Bin**, lengkap dengan **deteksi proses aktif** (*read-only*, tanpa *force-close*).
- **Sistem (Mode Admin / UAC):** Delivery Optimization, Windows Panther Logs (filter khusus `.log`, `.xml`, `.etl`), Windows Update Download Cache, dan WER — dilengkapi relaunch elevasi **Mode Admin (UAC)**.
- **Target Kustom & Whitelist:** Tersimpan di `%APPDATA%\RapiDisk\config.json` dengan pemilih folder native Windows.
- **Sticky Bottom Action Bar:** Mode **Simulasi (Dry-Run)**, default **Recycle Bin** (`SHFileOperationW` + `FOF_ALLOWUNDO`), *graceful skip* file terkunci, serta opsi **Hapus Permanen** dengan modal konfirmasi ganda.

### 3. Analisis Disk Visual & File Preview
- Scanner paralel multi-thread (*cancelable*), **sparse-aware** (`GetCompressedFileSizeW` — file *sparse* seperti image VM/emulator tampil sesuai ukuran fisik asli di disk), dan anti-junction (`FILE_ATTRIBUTE_REPARSE_POINT`).
- **Interactive Squarified Treemap** dengan *click drill-down*, breadcrumb navigasi, **Ranked Horizontal Bars**, serta panel **File Terbesar (> 250 MB)**.
- **File Preview (Foto, Video & Inspector):** Panel pratinjau sisi kanan yang dapat di-resize secara dinamis + **Modal Lightbox** (~84% viewport), navigasi keyboard (`←` / `→` / `Esc`), dekode foto langsung (`image`), thumbnail & metadata durasi/resolusi video bawaan Windows (`IShellItemImageFactory` + `IPropertyStore`), serta tombol buka di aplikasi default, Explorer (`/select`), dan Recycle Bin.

### 4. Pemeliharaan Windows & Relokasi Cache
- **WinSxS Cleanup (`DISM`)** hybrid UAC, **Disk Cleanup (`cleanmgr`)**, **Storage Sense**, **Recycle Bin**, dan **Cek Status Compact OS** (`compact /compactos:query`).
- **Auto-Relokasi Cache Developer (`npm` & `pnpm`)** ke drive paling lega (dengan pratinjau perintah, verifikasi otomatis, dan pembersihan opsional cache lama di `C:`), serta panduan + pintasan untuk **Adobe Media Cache** dan **Google DriveFS**.

### 5. Riwayat & Log Aktivitas
- Pencatatan otomatis ke `%APPDATA%\RapiDisk\history.json` lengkap dengan filter jenis aksi, tombol **Salin Log**, dan pintasan folder konfigurasi.

---

## Guardrail Keamanan
- **Hardcoded Deny-List:** Menolak keras penghapusan root drive (`C:\`–`Z:\`), `C:\Windows` (kecuali isi sub-target terkurasi eksplisit), `System32`, `SysWOW64`, `WinSxS`, `Program Files`, `Users`, root profil pengguna, dan folder data pribadi (`Documents`, `Pictures`, `Videos`, `Desktop`, `Music`, `Downloads`, `OneDrive`).
- **Whitelist Pengguna:** Path yang didaftarkan di Whitelist selalu dilindungi di seluruh fitur pembersihan dan analisis.
- **Anti-Junction / Symlink:** Selalu memeriksa `FILE_ATTRIBUTE_REPARSE_POINT` agar tidak pernah melintasi junction atau menghitung ganda.

---

## Cara Build (Windows `x86_64`)

### Prasyarat
- Rust toolchain `stable-x86_64-pc-windows-gnu` (`rustup`)
- MinGW-w64 (MSVCRT, mis. WinLibs) pada `PATH`

### Perintah
```powershell
# Jalankan seluruh unit test (50 tests)
cargo test

# Build rilis teroptimasi (menghasilkan 1 file target\release\rapidisk.exe ~5 MB)
cargo build --release

# (Opsional) Build Installer Windows (.exe) menggunakan Inno Setup 6
iscc /DMyAppVersion=1.4.0 installer\rapidisk.iss
```
Hasil installer tersimpan di `installer\dist\RapiDisk-v1.4.0-setup-x64.exe`.

---

## Dokumentasi
- Riwayat perubahan tiap rilis tersedia di [CHANGELOG.md](CHANGELOG.md).
- Spesifikasi produk & roadmap lengkap tersedia di [docs/PRD.md](docs/PRD.md).
