# RapiDisk

Aplikasi desktop Windows ringan berbasis **100% Pure Rust** (`eframe`/`egui` + Win32 API) untuk optimasi penyimpanan, pembersihan terkurasi yang aman, analisis disk visual (*Interactive Squarified Treemap* & *sparse-aware*), pratinjau foto/video, serta pemeliharaan sistem — dikompilasi menjadi **1 file `.exe` native (< 5 MB)** tanpa Node.js, WebView, maupun FFmpeg eksternal.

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
# Jalankan seluruh unit test (29 tests)
cargo test

# Build rilis teroptimasi (menghasilkan 1 file target\release\rapidisk.exe ~5 MB)
cargo build --release

# (Opsional) Build Installer Windows (.exe) menggunakan Inno Setup 6
iscc installer\rapidisk.iss
```
Hasil installer tersimpan di `installer\dist\RapiDisk-v1.0.0-setup-x64.exe`.

---

## Dokumentasi
- Spesifikasi produk & roadmap lengkap tersedia di [docs/PRD.md](docs/PRD.md).
