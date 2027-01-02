<p align="center"><img src="assets/rapidisk.png" alt="Ikon RapiDisk" width="96"></p>

<h1 align="center">RapiDisk</h1>

<p align="center"><b>Aplikasi desktop Windows ringan berbasis 100% Pure Rust untuk optimasi penyimpanan, analisis disk visual, &amp; salin file berkecepatan tinggi.</b><br>
Pembersih dinamis lintas PC, Interactive Squarified Treemap &amp; Flat File View, pratinjau foto/video, mesin Salin Cepat, dan pemeliharaan sistem.<br>
Dikompilasi menjadi 1 file <code>.exe</code> native (~5 MB) tanpa Node.js, WebView, maupun FFmpeg eksternal.</p>

<p align="center">
  <a href="https://github.com/reksipangkey/RapiDisk/releases/latest"><img src="https://img.shields.io/github/v/release/reksipangkey/RapiDisk?label=latest&style=flat-square" alt="Latest release"></a>
  <a href="https://github.com/reksipangkey/RapiDisk/releases"><img src="https://img.shields.io/github/downloads/reksipangkey/RapiDisk/total?style=flat-square" alt="Total downloads"></a>
  <a href="https://github.com/reksipangkey/RapiDisk/stargazers"><img src="https://img.shields.io/github/stars/reksipangkey/RapiDisk?style=flat-square" alt="Stars"></a>
</p>

<p align="center">
  <a href="https://github.com/reksipangkey/RapiDisk/releases/latest"><b>Download untuk Windows</b></a> &nbsp;·&nbsp;
  <a href="#download"><b>Installer &amp; Portable</b></a> &nbsp;·&nbsp;
  <a href="#fitur-utama">Fitur Utama</a> &nbsp;·&nbsp;
  <a href="#pintasan-keyboard">Pintasan Keyboard</a> &nbsp;·&nbsp;
  <a href="#cara-build-windows-x86_64">Cara Build</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a>
</p>

<!-- TODO: Tambahkan gambar hero preview ke assets/preview-home.webp lalu hapus komentar ini
<p align="center"><img src="assets/preview-home.webp" alt="Tampilan utama RapiDisk: Dasbor Drive dan Potensi Optimasi" width="760"></p>
-->

**Di halaman ini:** [Download](#download) · [Preview](#preview) · [Fitur Utama](#fitur-utama) · [Pintasan Keyboard](#pintasan-keyboard) · [Guardrail Keamanan](#guardrail-keamanan) · [Cara Build](#cara-build-windows-x86_64) · [Dokumentasi](#dokumentasi)

---

## Download

| Sistem | Unduh | Catatan |
|---|---|---|
| **Windows 10 / 11** (64-bit) | [**Installer (Setup)**](https://github.com/reksipangkey/RapiDisk/releases/latest) | Disarankan: `RapiDisk-vX.Y.Z-setup-x64.exe`, memasang shortcut Start Menu & Uninstaller otomatis |
| | [**Portable (`.exe`)**](https://github.com/reksipangkey/RapiDisk/releases/latest) | `RapiDisk-vX.Y.Z-portable-x64.exe` (~5 MB), langsung dijalankan tanpa instalasi |
| | [`SHA256SUMS.txt`](https://github.com/reksipangkey/RapiDisk/releases/latest) | Hash SHA-256 resmi untuk memverifikasi integritas file rilis |

- **Windows SmartScreen:** Saat pertama kali menjalankan installer/portable, Windows SmartScreen mungkin menampilkan peringatan karena binary belum ditandatangani sertifikat berbayar — klik **More info → Run anyway**.
- **Tanpa dependensi tambahan:** Tidak membutuhkan Node.js, WebView2, .NET Runtime, maupun FFmpeg eksternal.
- **Mode Admin (UAC):** Opsional; hanya diminta saat membersihkan kategori **Sistem**, menjalankan **WinSxS Cleanup (`DISM`)**, atau membaca **sensor suhu disk**.
- **Pembaruan Dalam Aplikasi (*In-App Updater*):** RapiDisk otomatis mengecek rilis terbaru di GitHub secara non-blocking saat dibuka (dapat diatur di modal pembaruan) serta mendukung unduh & pasang installer resmi lengkap dengan verifikasi **SHA-256** otomatis.

---

## Preview

*Screenshot preview aplikasi akan segera ditambahkan.*

<!-- TODO: Simpan gambar screenshot ke folder assets/ lalu hapus komentar ini untuk mengaktifkan galeri preview.
<p align="center"><img src="assets/preview-overview.webp" alt="Dasbor Drive RapiDisk dengan Donut Gauge dan Hero Card Potensi Optimasi" width="900"><br>
<sub><b>Dasbor Drive</b>: pemantauan ruang disk real-time dan total potensi optimasi</sub></p>

<table>
<tr>
<td width="50%"><img src="assets/shot-cleaner.webp" alt="Pembersih Terkurasi Dinamis RapiDisk"><br><sub><b>Pembersih Dinamis</b>: deteksi otomatis lintas PC &amp; kartu expandable per lokasi</sub></td>
<td width="50%"><img src="assets/shot-treemap.webp" alt="Analisis Disk Visual Interactive Squarified Treemap"><br><sub><b>Analisis Disk Visual</b>: Squarified Treemap interaktif, Flat View &amp; sparse-aware</sub></td>
</tr>
<tr>
<td><img src="assets/shot-fastcopy.webp" alt="Salin Cepat dengan grafik kecepatan live"><br><sub><b>Salin Cepat</b>: pipeline 8 MB, worker paralel, Instant Move &amp; grafik MB/s</sub></td>
<td><img src="assets/shot-preview.webp" alt="File Preview dan Modal Lightbox foto serta video"><br><sub><b>File Preview &amp; Lightbox</b>: pratinjau foto, thumbnail &amp; metadata video</sub></td>
</tr>
</table>
-->

---

## Fitur Utama

### 1. Dasbor Drive (*Overview*)
- Pemantauan real-time seluruh drive lokal/USB dengan **Donut Gauge** melingkar beranimasi (`egui::Painter`) dan indikator kesehatan (**Sehat** ≥ 25%, **Waspada** 15%–24%, **Kritis** < 15%).
- **Informasi & Log Suhu Disk Real-Time:** Pembacaan sensor NVMe/SATA via Pure Win32 IOCTL (`StorageDeviceTemperatureProperty` + NVMe Log Page `0x02` + fallback `SMART_RCV_DRIVE_DATA`) dengan badge pill termometer, **mini-sparkline + Min/Maks & tren 1 menit** pada tiap kartu drive, perekaman kontinu tiap 5 detik lintas semua tab ke `%APPDATA%\RapiDisk\temp_log.json` (*rolling* 24 jam), serta Toast peringatan suhu panas & lonjakan cepat (`≥ +8 °C / 1 mnt`).
- **Hero Card "Potensi Optimasi"** menampilkan animasi *count-up* KPI, bar komposisi kategori (*Aman*, *Browser & Kreatif*, *Sistem*), serta **Total Pernah Dihemat** kumulatif lintas sesi.

### 2. Pembersih Terkurasi Dinamis (*Dynamic Cleaner*)
- **Deteksi Dinamis Lintas PC:** Otomatis memindai folder cache aman yang benar-benar ada pada perangkat saat ini — meliputi seluruh folder `*-updater` & `SquirrelTemp` di `%LOCALAPPDATA%`, cache GPU sesuai vendor (**NVIDIA**, **AMD**, **Intel**, **DirectX**), developer caches (**npm**, **pnpm**, **pip**, **Yarn**, **uv**, **NuGet**, **Go**, **Bun**, **Gradle**), cache multi-profil browser (**Chrome**, **Edge**, **Brave**, **Opera / Opera GX**, **Vivaldi**, **Mozilla Firefox `cache2`** — *cookies*, *password*, dan *bookmark* tetap aman), serta cache aplikasi desktop populer (**Adobe**, **Discord**, **Spotify**, **VS Code**, **Steam**, **CapCut**) lengkap dengan **deteksi proses aktif** (*read-only*).
- **Tampil Sesuai Temuan & Kartu Expandable:** Target kosong (`0 B`) disembunyikan secara default (tersedia toggle *"Tampilkan target kosong"*) dan diurutkan dari terbesar ke terkecil. Setiap kartu target dapat di-expand untuk melihat rincian tiap folder temuan, membuka folder spesifik, serta mencentang/mengecualikan **per sub-lokasi**.
- **Sistem (Mode Admin / UAC):** Delivery Optimization, Windows Panther Logs (filter khusus `.log`, `.xml`, `.etl`), Windows Update Download Cache, dan WER — dilengkapi relaunch elevasi **Mode Admin (UAC)**.
- **Target Kustom & Whitelist:** Tersimpan di `%APPDATA%\RapiDisk\config.json` dengan pemilih folder native Windows.
- **Sticky Bottom Action Bar:** Mode **Simulasi (Dry-Run)**, default **Recycle Bin** (`SHFileOperationW` + `FOF_ALLOWUNDO`), *graceful skip* file terkunci, serta opsi **Hapus Permanen** dengan modal konfirmasi ganda.

### 3. Analisis Disk Visual, Tampilan Flat & File Preview
- **Scanner Cepat & Hemat RAM:** Berbasis Win32 `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`, *long path* `\\?\`), *parallel fan-out* kedalaman 2, **sparse-aware** (`GetCompressedFileSizeW` selektif), anti-junction (`FILE_ATTRIBUTE_REPARSE_POINT`), **Pindai Folder Ini** (*in-place subtree rescan*), serta **Cache per-drive** di memori untuk perpindahan antar-drive secara instan.
- **Interactive Squarified Treemap & Ranked Bars:** Animasi *Zoom-Pop* + *hover glow* halus (0% CPU saat diam), *click drill-down*, breadcrumb navigasi, dan daftar **File Terbesar (> 250 MB)**.
- **Sub-Tab "Semua File — Flat":** Menampilkan seluruh file di bawah folder aktif beserta semua subfoldernya dalam satu daftar rata tanpa folder — lengkap dengan search bar kustom, filter kategori (*Foto*, *Video*, *Arsip/Installer*, *Lainnya*), pengurutan (*Terbesar*, *Terkecil*, *Nama A–Z*), path relatif subfolder + tooltip path lengkap, dan paginasi bertahap 200 item.
- **Multi-Seleksi & Aksi Cepat:** Checkbox per baris + `Shift+Klik` rentang, **Pilih Semua / Batal Pilih**, hapus massal ke Recycle Bin di latar belakang, tombol **Salin / Pindah (N)** langsung ke tab **Salin Cepat**, serta tombol **Explorer** native (`SHOpenFolderAndSelectItems`).
- **File Preview (Foto, Video & Inspector):** Panel pratinjau sisi kanan yang dapat di-resize secara dinamis + **Modal Lightbox** (~84% viewport), **Live Preview** saat navigasi keyboard, dekode foto langsung (`image`), dan thumbnail + metadata durasi/resolusi video bawaan Windows (`IShellItemImageFactory` + `IPropertyStore`).

### 4. Analisa File Duplikat (*Duplicate Files Finder*)
- **Pipeline 3-Tahap Akurat 100% & Berkecepatan Tinggi:** Enumerasi paralel multi-core Win32 `FindFirstFileExW` (*zero-allocation*), Pre-Hash 2-lapis `4 KB` awal → tengah/akhir dengan deteksi **anti-hardlink NTFS** inline (`GetFileInformationByHandle`), serta verifikasi Full **SHA-256 berakselerasi hardware** via Windows CNG (`bcrypt.dll` SHA-NI/AVX2 + `FILE_FLAG_SEQUENTIAL_SCAN` + buffer 1 MB).
- **Multi-Folder / Lintas Drive & Smart Auto-Select:** Mendukung pemindaian banyak folder/drive sekaligus, **Drag & Drop** folder, tombol pintas **Cari Duplikat** dari Analisis Disk, filter ukuran minimum & kategori file, opsi cepat **Lewati folder dev** (`node_modules`, `.git`, `target`, `.venv`), **Smart Auto-Select** (*Pertahankan Terlama / Terbaru / Path Terpendek*) dengan guard wajib menyisakan 1 salinan asli, panel **File Preview** terintegrasi, serta hapus via **Recycle Bin** (default) / **Permanen** (konfirmasi ganda).

### 5. Salin & Pindah Cepat (*Fast Copy Engine*) & Integrasi Windows Explorer
- **Integrasi Menu Klik Kanan Windows Explorer (HKCU, tanpa Admin):** Submenu rapi **`RapiDisk ▸`** pada klik kanan file, folder, area kosong folder, & drive — mendukung **Salin/Pindah Cepat** (multi-file *single-instance* via Named Pipe IPC), **Tempel dengan RapiDisk** otomatis dari Clipboard (`Ctrl+C` / `Ctrl+X`), tombol toggle 1-klik di Tab Salin Cepat, serta opsi centang pada Installer Inno Setup.
- **Mesin Transfer Adaptif Pure Rust + Win32:**
  - **File Besar (`≥ 16 MB`):** *Double-buffered 8 MB streaming pipeline* (pembaca & penulis bekerja simultan) + **pra-alokasi ukuran NTFS** + `FILE_FLAG_SEQUENTIAL_SCAN`.
  - **Ribuan File Kecil (`< 16 MB`):** Enumerasi cepat `FindFirstFileExW` + **worker pool multi-thread adaptif** (*Auto / 2 / 4 / 8 / 12* thread) dengan buffer reusable per thread.
  - **Instant Move (`< 5 ms`):** Perpindahan instan otomatis saat mode **Pindah (Move)** pada partisi/drive yang sama.
- **Input Fleksibel & Kontrol Penuh:** Mendukung **Drag & Drop** dari Windows Explorer, pemilih multi-file native (`GetOpenFileNameW`), kirim langsung dari seleksi **Analisis Disk**, pelestarian timestamp asli (`SetFileTime`), **4 kebijakan konflik** (*Smart Skip*, *Timpa Semua*, *Lewati Ada*, *Ganti Nama*), opsi **Verifikasi Integritas (Checksum)**, **Jeda / Lanjutkan / Batal**, grafik sparkline kecepatan live (`MB/s`) & ETA, serta *graceful skip* dengan tombol **Coba Ulang yang Gagal**.

### 6. Pemeliharaan Windows & Relokasi Cache
- **WinSxS Cleanup (`DISM`)** hybrid UAC, **Disk Cleanup (`cleanmgr`)**, **Storage Sense**, **Recycle Bin**, dan **Cek Status Compact OS** (`compact /compactos:query`).
- **Auto-Relokasi Cache Developer (`npm` & `pnpm`)** ke drive paling lega (dengan pratinjau perintah, verifikasi otomatis, dan pembersihan opsional cache lama di `C:`), serta panduan + pintasan untuk **Adobe Media Cache** dan **Google DriveFS**.

### 7. Riwayat Aktivitas & Log Suhu Drive
- **Log Aktivitas:** Pencatatan permanen ke `%APPDATA%\RapiDisk\history.json` lengkap dengan filter jenis aksi (*Dry-Run*, *Recycle Bin*, *Permanen*, *Hapus Analyzer*, *Hapus Duplikat*, *Relokasi*, *Pemeliharaan*, *Salin Cepat*), tombol **Salin Log**, dan pintasan folder konfigurasi.
- **Log Suhu Drive:** Grafik garis multi-disk interaktif (*hover crosshair* per waktu), filter disk & rentang waktu (*15 Menit / 1 Jam / 6 Jam / 24 Jam*), 4 KPI (*Saat Ini*, *Minimum*, *Rata-Rata*, *Puncak*), tabel perubahan suhu (`Δ ≠ 0`), serta tombol **Ekspor CSV** dan **Salin Log**.

---

## Pintasan Keyboard

Tekan **`?`** atau **`F1`** kapan saja di dalam aplikasi (atau klik tombol **`?`** di footer Sidebar) untuk membuka panduan pintasan. Seluruh pintasan otomatis nonaktif saat mengetik di kotak input teks.

| Konteks | Tombol | Aksi |
|---|---|---|
| **Global** | `Ctrl + 1..7` | Berpindah antar 7 tab (*Dasbor*, *Pembersih*, *Analisis Disk*, *File Duplikat*, *Salin Cepat*, *Pemeliharaan*, *Riwayat*) |
| **Global** | `F5` / `PgUp` / `PgDn` | Pindai ulang kontekstual / Scroll halaman cepat di semua tab |
| **Global** | `?` atau `F1` | Buka / tutup Modal Panduan Pintasan Keyboard |
| **Analisis Disk & Duplikat** | `↑` / `↓`, `Home` / `End` | Geser kursor fokus baris + *auto-scroll* + **Live Preview** (saat panel Preview terbuka) |
| **Analisis Disk & Duplikat** | `Shift + ↑/↓` / `Ctrl + A` | Seleksi rentang aman / Pilih semua (Smart Select aman di Duplikat) |
| **Analisis Disk & Duplikat** | `Space` / `Enter` / `Backspace` | Centang baris fokus / Masuk folder atau buka Preview & Lightbox / Naik level folder |
| **Analisis Disk & Duplikat** | `Delete` → `Enter` | Buka Modal Konfirmasi Recycle Bin → konfirmasi cepat (`Esc` untuk batal) |
| **Pembersih & Salin Cepat** | `↑`/`↓`, `Space`, `Enter`/`←`/`→`, `Delete` | Navigasi target/antrean, centang target atau Jeda/Lanjut transfer, *expand/collapse* sub-lokasi, hapus item antrean |
| **Preview / Modal** | `←` / `→` / `Esc` | File prev/next saat Preview aktif / Tutup modal, Lightbox, Preview, atau bersihkan pilihan |

---

## Guardrail Keamanan
- **Hardcoded Deny-List:** Menolak keras penghapusan root drive (`C:\`–`Z:\`), `C:\Windows` (kecuali isi sub-target terkurasi eksplisit), `System32`, `SysWOW64`, `WinSxS`, `Program Files`, `Users`, root profil pengguna, dan folder data pribadi (`Documents`, `Pictures`, `Videos`, `Desktop`, `Music`, `Downloads`, `OneDrive`).
- **Whitelist Pengguna:** Path yang didaftarkan di Whitelist selalu dilindungi di seluruh fitur pembersihan dan analisis.
- **Anti-Junction & Anti-Rekursi:** Selalu memeriksa `FILE_ATTRIBUTE_REPARSE_POINT` agar tidak melintasi junction/symlink, serta memblokir penyalinan folder ke dalam dirinya sendiri pada fitur **Salin Cepat**.

---

## Cara Build (Windows `x86_64`)

### Prasyarat
- Rust toolchain `stable-x86_64-pc-windows-gnu` (`rustup`)
- MinGW-w64 (MSVCRT, mis. WinLibs) pada `PATH`

### Perintah
```powershell
# Jalankan seluruh unit test (74 tests)
cargo test

# Build rilis teroptimasi (menghasilkan 1 file target\release\rapidisk.exe ~5,6 MB)
cargo build --release

# (Opsional) Build Installer Windows (.exe) menggunakan Inno Setup 6
iscc /DMyAppVersion=1.7.0 installer\rapidisk.iss
```
Hasil installer tersimpan di `installer\dist\RapiDisk-v1.7.0-setup-x64.exe`.

---

## Dokumentasi
- Riwayat perubahan lengkap tiap rilis tersedia di [CHANGELOG.md](CHANGELOG.md).
- Spesifikasi produk & roadmap tersedia di [docs/PRD.md](docs/PRD.md).
