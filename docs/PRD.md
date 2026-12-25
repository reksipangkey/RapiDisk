# PRD v1.2 — RapiDisk (Aplikasi Desktop Optimasi Penyimpanan Berbasis Rust)

> [!IMPORTANT]
> Dokumen ini adalah **PRD v1.2 (Pengembangan Bertahap)** yang mengunci arsitektur, keamanan, **Sistem Desain UI Modern**, dan **Roadmap Bertahap (Fase 0 – Fase 4)**. Pengembangan dilakukan **fase demi fase** — setiap fase menghasilkan `rapidisk.exe` yang dapat dijalankan, diuji, dan dikonfirmasi sebelum lanjut ke fase berikutnya.

---

## 1. Ringkasan Produk

- **Nama Proyek:** `RapiDisk`
- **Lokasi Proyek:** `./rapidisk`
- **Teknologi:** **100% Pure Rust** (`eframe` / `egui` dengan *Custom Theme* + custom `egui::Painter` widgets) — menghasilkan **1 file `.exe` native ringan** (< 15 MB) tanpa Node.js atau WebView.
- **Mode & Bahasa:** **On-demand desktop app** (tidak berjalan di background), **Bahasa Indonesia**, **Dark Mode (*Sleek Dark Precision*)**.
- **Target Platform:** Windows 10 / 11 (`x86_64`).

---

## 2. Sistem Desain UI Modern (*Sleek Dark Precision* — Gaya Linear / Raycast)

### 2.1. Palet Warna & Hierarki Permukaan
| Token | Hex | Fungsi |
| :--- | :---: | :--- |
| `bg_canvas` | `#0B0D12` | Latar kanvas utama & warna Native DWM Titlebar Windows 11 |
| `bg_sidebar` | `#0E1118` | Panel navigasi kiri (~210px) dengan batas kanan halus `1px` |
| `bg_card` | `#131722` | Permukaan kartu utama (*elevated card*, radius sudut `12px`) |
| `bg_card_hover` | `#191F2E` | Status hover kartu & baris interaktif |
| `bg_inset` | `#0D1017` | Input field, log console, dan track progress bar |
| `border_subtle` | `#1F2636` | Garis tepi halus `1px` pemisah kartu & section |
| `text_primary` | `#F1F5F9` | Judul, angka KPI, nama target |
| `text_secondary` | `#94A3B8` | Deskripsi, path, label sekunder |
| `accent_cyan` | `#22D3EE` | Aksi utama, tombol aktif, sorotan navigasi |
| `status_emerald` | `#10B981` | Drive sehat (bebas ≥ 25%), kategori Aman, mode Admin aktif |
| `status_amber` | `#F59E0B` | Drive waspada (bebas 15%–24%), peringatan aplikasi sedang berjalan |
| `status_rose` | `#F43F5E` | Drive kritis (bebas < 15%), mode Hapus Permanen, error |

### 2.2. Tipografi & Ikonografi Native
- **Font UI Utama:** `Segoe UI` (`C:\Windows\Fonts\segoeui.ttf`) + bold khusus (`segoeuib.ttf`) untuk judul dan angka KPI — tajam di HiDPI tanpa memperbesar ukuran `.exe` (dengan fallback otomatis ke font bawaan `egui`).
- **Font Monospace:** `Consolas` (`C:\Windows\Fonts\consola.ttf`) untuk ukuran file (`9,48 GB`), path direktori, dan output log agar rata & mudah dipindai mata.
- **Ikon Vektor:** Digambar langsung via `egui::Painter` (tajam di segala skala DPI, tanpa risiko kotak kosong/missing glyph).

### 2.3. Bingkai Jendela, Layout & Umpan Balik Interaksi
1. **Native Windows 11 Dark Titlebar:** Menggunakan Win32 `DwmSetWindowAttribute` (`DWMWA_USE_IMMERSIVE_DARK_MODE` + `DWMWA_CAPTION_COLOR = #0B0D12`) agar titlebar menyatu mulus dengan latar obsidian sambil mempertahankan penuh Windows Snap (`Win + Panah`), sudut membulat native, dan resize mulus.
2. **Left Sidebar Navigasi (~210px):**
   - Header branding `RapiDisk` + tagline ringkas.
   - 5 menu navigasi dengan ikon vektor + **badge dinamis** (mis. total potensi hemat GB di menu Pembersih & indikator kritis pada Dasbor):
     1. **Dasbor**
     2. **Pembersih**
     3. **Analisis Disk**
     4. **Pemeliharaan**
     5. **Riwayat & Log**
   - Footer sidebar: Badge status `Mode Standar` / `Mode Admin` + tombol **"Mode Admin"** (relaunch elevated via UAC) dan tombol **"Pindai Ulang"**.
3. **Airy Modern Cards:** Jarak antar-kartu lega (`14–16px`), padding internal kartu `16px`, transisi hover & progres halus menggunakan animasi bawaan `egui` (`animate_value_with_time` / `animate_bool`).
4. **Sticky Bottom Action Bar (khusus Tab Pembersih):** Bilah aksi menempel permanen di bagian bawah layar (tidak ikut scroll) menampilkan:
   - Total target & ukuran terpilih (`mis. 6 target dipilih • 21,38 GB`).
   - Switch **Mode Hapus:** `Recycle Bin` (default, aman) vs `Permanen` (aksen merah + konfirmasi ganda).
   - Tombol **"Simulasi (Dry-Run)"** dan tombol utama **"Bersihkan Sekarang"**.
5. **Floating Toast Notifications:** Notifikasi mengambang elegan di pojok kanan bawah (hilang otomatis setelah 4 detik) untuk hasil scan, simulasi, pembersihan selesai, salin log, atau peringatan file terkunci.

---

## 3. Spesifikasi Fungsional per Tab

Setiap fitur ditandai dengan fase pengembangannya (`Fase 0` s.d. `Fase 4`) sesuai **Bagian 5 (Roadmap Pengembangan Bertahap)**.

### 3.1. Tab 1 — Dasbor Drive (*Overview*) `[Fase 1]`
- **Kartu Drive dengan Ring / Donut Gauge (`egui::Painter`):**
  - Setiap drive (`C:`, `D:`, `E:`, `F:`, dst.) ditampilkan dalam grid kartu modern dengan **Donut Gauge melingkar** (persentase terpakai di tengah, warna sesuai tingkat kesehatan: Emerald / Amber / Rose).
  - Detail: Terpakai / Total / Sisa ruang + label status (`Sehat`, `Waspada`, `Kritis`).
  - Tombol cepat: **"Explorer"** `[Fase 1]` dan **"Analisis"** (langsung pindah & pindai drive tersebut di Tab Analisis Disk) `[Fase 3]`.
- **Hero Card "Potensi Optimasi":** Menampilkan total GB yang siap dibersihkan dari pemindaian terbaru, pemecahan per kategori (*Aman* `[Fase 1]`, *Browser/Kreatif* & *Sistem* `[Fase 2]`), total kumulatif ruang yang pernah dihemat `[Fase 4]`, serta tombol cepat menuju Tab Pembersih.

### 3.2. Tab 2 — Pembersih Terkurasi (*Curated Cleaner*) `[Fase 1–2]`
Target dikelompokkan dalam 4 bagian kartu yang rapi dengan **checkbox**, **ukuran fisik di disk**, **jumlah file**, **badge status proses aktif** `[Fase 2]`, dan tombol **Buka Folder**:
1. **Aman (*Safe Quick Clean* — dicentang default) `[Fase 1]`:**
   - `C:\adobeTemp` (sisa ekstraksi installer `ETR*.tmp`)
   - User Temp (`%TEMP%`) & Windows Temp (`C:\Windows\Temp`)
   - Windows CrashDumps (`%LOCALAPPDATA%\CrashDumps`)
   - App Updaters (`tiktok live studio-updater`, `antigravity-updater`)
   - NVIDIA Shader Cache (`DXCache`, `D3DSCache`) & NVIDIA Driver Downloader (`C:\ProgramData\NVIDIA Corporation\Downloader`)
   - Developer Caches (`npm-cache`, `pnpm-cache`, `pip`, `yarn`, `uv`)
2. **Browser & Kreatif (*Perlu Konfirmasi* — tidak dicentang default) `[Fase 2]`:**
   - Adobe Media Cache (`%APPDATA%\Adobe\Common\Media Cache*`) — badge peringatan jika `AfterFX.exe` / `Photoshop.exe` / `Adobe Premiere Pro.exe` sedang aktif.
   - Browser Cache multi-profil (Chrome, Edge, Brave — **khusus folder cache**, tidak menyentuh cookies/password/bookmark) — badge peringatan jika browser terkait sedang aktif.
   - Kosongkan Recycle Bin (`SHEmptyRecycleBinW`).
3. **Sistem (*Memerlukan Mode Administrator*) `[Fase 2]`:**
   - Delivery Optimization Cache (`C:\Windows\ServiceProfiles\...\DeliveryOptimization\Cache`)
   - Windows Setup/Upgrade Logs (`C:\Windows\Panther` — khusus `.log`, `.xml`, `.etl`)
   - Windows Update Download Cache (`C:\Windows\SoftwareDistribution\Download`)
   - Windows Error Reporting (`C:\ProgramData\Microsoft\Windows\WER`)
   - *(Jika masih di Mode Standar, item ditandai gembok + tombol cepat "Aktifkan Mode Admin").*
4. **Target Kustom & Whitelist (`%APPDATA%\RapiDisk\config.json`) `[Fase 2]`:**
   - Tambah/hapus folder target kustom sendiri.
   - Kelola daftar **Whitelist (pengecualian)** yang dipastikan tidak akan pernah dihapus.

**Mekanisme Eksekusi:**
- **Graceful Skip `[Fase 1]` & Deteksi Proses Aktif `[Fase 2]`:** Otomatis melewati (*skip*) file yang sedang terkunci sambil mencatatnya ke log; di Fase 2 ditambahkan pemeriksaan proses berjalan via `CreateToolhelp32Snapshot` untuk menampilkan peringatan jika aplikasi terkait sedang terbuka (**tidak pernah menutup paksa proses pengguna**).
- **Dry-Run `[Fase 1]`:** Simulasi penuh tanpa menghapus apa pun, menampilkan dialog/panel hasil estimasi ruang & file terkunci.
- **Recycle Bin Default `[Fase 1]` + Toggle Permanen `[Fase 2]`:** Default mengirim ke Recycle Bin (`SHFileOperationW` + `FOF_ALLOWUNDO`); mode Permanen membutuhkan konfirmasi modal eksplisit sebelum eksekusi.

### 3.3. Tab 3 — Analisis Disk Visual (*Disk Usage Analyzer*) `[Fase 3]`
- **Toolbar Scan:** Pilihan drive (`C:`, `D:`, `E:`, `F:`) atau path kustom, tombol **Pindai / Batal**, indikator progres real-time (jumlah file & folder terpindai).
- **Interactive Squarified Treemap (`egui::Painter`):**
  - Peta kotak proporsional dengan sudut membulat, pewarnaan harmonis per direktori, efek *hover highlight*, tooltip detail (*Size on Disk*, *Logical Size*, % dari parent, penanda `[Sparse]`), dan **klik langsung untuk *drill-down*** masuk ke subfolder!
- **Breadcrumb Navigasi** (`C:\  ›  Users  ›  User  ›  AppData  ›  Local`) + tombol **Naik Level**.
- **Ranked Horizontal Bars & Panel File Terbesar (> 250 MB):**
  - Daftar folder & file terurut dari terbesar, dilengkapi bar visual proporsional dan ukuran fisik akurat (`GetCompressedFileSizeW` — sehingga sparse file seperti `userdata.img` Google Play Games 512 GB tampil sesuai ukuran fisik aslinya di disk).
  - Tombol aksi per item: **"Explorer"** (`explorer /select,<path>`) dan **"Recycle Bin"** (dilindungi *hardcoded safety guardrail* + dialog konfirmasi; otomatis dinonaktifkan untuk folder sistem kritis & Whitelist).

### 3.4. Tab 4 — Pemeliharaan Windows & Relokasi Cache `[Fase 4]`
1. **Pemeliharaan Windows (Hybrid Elevated Sub-Command):**
   - **WinSxS Cleanup (`DISM`)**: menjalankan `DISM /Online /Cleanup-Image /StartComponentCleanup` secara elevated (1x UAC bila belum Admin).
   - **Disk Cleanup Windows (`cleanmgr`)** & **Storage Sense (`ms-settings:storagesense`)**.
   - **Kosongkan Recycle Bin** & **Cek Status Compact OS** (`compact /compactos:query`).
2. **Helper Relokasi Cache ke Drive Lega (mis. `F:\`):**
   - **Auto-Relokasi Aman (`npm` & `pnpm`):** Memilih folder tujuan (saran default `F:\DevCache\npm-cache` & `F:\DevCache\pnpm-store`), pratinjau perintah konfigurasi, eksekusi `npm config set cache` / `pnpm config set store-dir`, pembersihan cache lama di `C:`, dan verifikasi.
   - **Panduan & Pintasan Terarah (`Adobe Media Cache` & `Google DriveFS`):** Menampilkan ukuran saat ini di `C:`, langkah singkat pemindahan lewat menu *Preferences* resmi masing-masing aplikasi, dan tombol buka folder cache.

### 3.5. Tab 5 — Riwayat & Log Aktivitas `[Fase 4]`
- Menyimpan dan menampilkan riwayat seluruh sesi (*Dry-Run*, *Recycle Bin*, *Permanen*, *Hapus Analyzer*, *Relokasi*) di `%APPDATA%\RapiDisk\history.json`.
- Filter cepat berdasarkan jenis aksi, tombol **Salin Log**, dan tombol **Buka Folder Konfigurasi**.

---

## 4. Guardrail Keamanan (Non-Negotiable)

```mermaid
flowchart LR
    A[Permintaan Hapus] --> B[Canonicalize Path]
    B --> C{Protected System Path?}
    C -- Ya --> X[TOLAK KERAS]
    C -- Tidak --> D{Di Whitelist User?}
    D -- Ya --> X
    D -- Tidak --> E{Reparse Point / Junction?}
    E -- Ya --> Y[LEWATI / Jangan Ikuti]
    E -- Tidak --> F{Dry-Run?}
    F -- Ya --> G[Catat Simulasi]
    F -- Tidak --> H{Mode Hapus}
    H -- Recycle Bin --> I[SHFileOperationW FOF_ALLOWUNDO]
    H -- Permanen --> J[Modal Konfirmasi -> remove]
```

- **Hardcoded Deny-List:** Menolak keras penghapusan root drive (`C:\`–`Z:\`), `C:\Windows` (kecuali sub-target terkurasi eksplisit), `System32`, `WinSxS`, `Program Files`, `Program Files (x86)`, `Users`, root profil user, dan folder data pribadi (`Documents`, `Pictures`, `Videos`, `Desktop`, `Music`) dari aturan pembersih otomatis.
- **Anti-Junction / Symlink:** Selalu memeriksa `FILE_ATTRIBUTE_REPARSE_POINT` agar tidak pernah menghapus lintas-drive atau menghitung ganda.

---

## 5. Roadmap Pengembangan Bertahap (*Phased Implementation Plan*)

Setiap fase dirancang agar menghasilkan aplikasi yang **dapat dikompilasi, dijalankan, dan diverifikasi secara independen** sebelum melanjutkan ke fase berikutnya. Seluruh kode ditempatkan di direktori proyek `rapidisk/`.

### Ringkasan Fase
| Fase | Fokus Utama | Status |
| :--- | :--- | :---: |
| **Fase 0** | Setup Toolchain Rust & Kerangka UI (*Walking Skeleton*) | `Selesai` |
| **Fase 1** | **MVP Inti:** Guardrail Keamanan, Dasbor Drive & Pembersih Aman | `Selesai` |
| **Fase 2** | Pembersih Lanjutan (Browser/Kreatif/Sistem), Mode Admin & Konfigurasi | `Selesai` |
| **Fase 3** | Analisis Disk Visual (Scanner Paralel *Sparse-Aware* & Treemap) | `Selesai` |
| **Fase 4** | Pemeliharaan Windows, Relokasi Cache, Riwayat Log & Release Polish | `Selesai` |

---

### Fase 0 — Fondasi, Toolchain & Kerangka UI (*Walking Skeleton*)
**Tujuan:** Menyiapkan lingkungan build Rust ringan dan fondasi visual *Sleek Dark Precision* agar setiap fitur berikutnya tinggal dipasang ke dalam kerangka yang rapi.
- **Ruang Lingkup:**
  1. Instalasi & verifikasi toolchain Rust (`rustup` + target `x86_64-pc-windows-gnu` + MinGW-w64) jika belum tersedia.
  2. Scaffold proyek modular di direktori `rapidisk/` (`src/ui/`, `src/core/`, dll.).
  3. Implementasi tema *Sleek Dark Precision*, pemuatan font `Segoe UI` + `Consolas` (dengan fallback aman), ikon vektor `egui::Painter`, dan Native Windows 11 Dark Titlebar (`DwmSetWindowAttribute`).
  4. Layout shell: Left Sidebar (5 menu + indikator Mode Standar/Admin) dan sistem Floating Toast Notification. Tab yang belum diimplementasikan menampilkan *empty state* rapi.
- **Kriteria Selesai (*Definition of Done*):**
  - `cargo build` sukses tanpa error.
  - Jendela `RapiDisk` terbuka dengan titlebar gelap native, navigasi 5 tab responsif, dan toast uji berjalan mulus.

### Fase 1 — MVP Inti: Keamanan, Dasbor Drive & Pembersih Aman
**Tujuan:** Menghasilkan versi pertama yang sudah **aman dan langsung berguna** untuk memantau kapasitas drive dan membersihkan sampah aman.
- **Ruang Lingkup:**
  1. **Modul `safety`:** Canonicalize path, *hardcoded deny-list*, dan pemeriksaan anti-junction/symlink (`FILE_ATTRIBUTE_REPARSE_POINT`) lengkap dengan unit tests (`cargo test`).
  2. **Modul `drives` + Tab 1 (Dasbor):** Pembacaan real-time seluruh drive lokal, kartu drive dengan **Donut Gauge** (`egui::Painter`), status kesehatan (Sehat/Waspada/Kritis), tombol buka Explorer, dan Hero Card "Potensi Optimasi".
  3. **Modul `cleaner` (Tahap 1) + Tab 2 (Grup Aman):** Pemindaian 6 target *Safe Quick Clean*, *Sticky Bottom Action Bar*, mode **Simulasi (Dry-Run)**, penghapusan ke **Recycle Bin** (`SHFileOperationW` + `FOF_ALLOWUNDO`), dan *graceful skip* file terkunci.
- **Kriteria Selesai (*Definition of Done*):**
  - Seluruh unit test modul `safety` dan `cleaner` (dry-run) lulus (`cargo test`).
  - Uji nyata di sistem: Dasbor menampilkan angka drive akurat; Dry-Run tidak menghapus file apa pun; aksi Bersihkan memindahkan file sampah aman ke Recycle Bin tanpa crash pada file terkunci.

### Fase 2 — Pembersih Lanjutan, Deteksi Proses, Mode Admin & Whitelist
**Tujuan:** Melengkapi seluruh kapabilitas Tab Pembersih termasuk target Browser/Kreatif, target Sistem (UAC), kustomisasi pengguna, dan opsi hapus permanen.
- **Ruang Lingkup:**
  1. **Modul `process`:** Deteksi proses aktif via `CreateToolhelp32Snapshot` untuk menampilkan badge peringatan (Adobe, Chrome, Edge, Brave) tanpa *force close*.
  2. **Pembersih Grup 2 (Browser & Kreatif):** Adobe Media Cache, Browser Cache multi-profil (hanya folder cache), dan kosongkan Recycle Bin (`SHEmptyRecycleBinW`).
  3. **Pembersih Grup 3 (Sistem) & Mode Admin:** Deteksi status elevasi, tombol **"Mode Admin"** (relaunch UAC) di footer sidebar, indikator gembok pada Mode Standar, serta target Delivery Optimization, Panther logs, SoftwareDistribution, dan WER.
  4. **Pembersih Grup 4 (`config.json`):** Manajemen target kustom & daftar **Whitelist** di `%APPDATA%\RapiDisk\config.json` yang terhubung ke modul `safety`.
  5. **Mode Hapus Permanen:** Switch Recycle Bin / Permanen dengan dialog modal konfirmasi ganda.
- **Kriteria Selesai (*Definition of Done*):**
  - Unit test Whitelist & guardrails lulus.
  - Uji nyata: Deteksi browser/aplikasi aktif tampil akurat; relaunch Mode Admin membuka kunci grup Sistem; path di Whitelist benar-benar ditolak saat simulasi maupun eksekusi.

### Fase 3 — Analisis Disk Visual (*Disk Usage Analyzer*)
**Tujuan:** Menyediakan alat visual untuk menemukan folder dan file raksasa secara cepat dan akurat (termasuk *sparse file*).
- **Ruang Lingkup:**
  1. **Modul `scanner`:** Pemindai direktori paralel (background thread, UI tetap 60 FPS), mendukung tombol **Batal**, anti-junction/symlink, dan *sparse-aware* (`GetCompressedFileSizeW`).
  2. **Tab 3 (Analisis Disk):** Toolbar pilih drive/path kustom + progres real-time, **Interactive Squarified Treemap** (`egui::Painter`) dengan *hover highlight*, tooltip detail (`Size on Disk`, `Logical Size`, `[Sparse]`), dan klik *drill-down*.
  3. **Navigasi & Daftar:** Breadcrumb + tombol Naik Level, Ranked Horizontal Bars, serta panel **File Terbesar (> 250 MB)**.
  4. **Aksi & Integrasi:** Tombol **"Explorer"** (`explorer /select,<path>`) dan **"Recycle Bin"** (terlindungi `safety` + konfirmasi), serta aktivasi tombol **"Analisis"** pada kartu drive di Tab Dasbor.
- **Kriteria Selesai (*Definition of Done*):**
  - Pemindaian Drive `C:`–`F:` dapat dibatalkan kapan saja tanpa freeze UI.
  - Sparse file tampil sesuai ukuran fisik sebenarnya di disk dan item sistem/whitelist tidak bisa dihapus dari analyzer.

### Fase 4 — Pemeliharaan Windows, Relokasi Cache, Riwayat & Release Polish
**Tujuan:** Menuntaskan fitur pemeliharaan sistem, relokasi cache ke drive lega, pencatatan riwayat permanen, serta optimasi rilis final.
- **Ruang Lingkup:**
  1. **Modul `maintenance` & `relocate` + Tab 4:**
     - DISM WinSxS Cleanup (elevated), `cleanmgr`, Storage Sense, Kosongkan Recycle Bin, dan query Compact OS.
     - Auto-relokasi `npm` & `pnpm` (dengan pratinjau perintah & verifikasi) serta panduan + pintasan untuk Adobe Media Cache & Google DriveFS.
  2. **Modul `history` + Tab 5 (Riwayat & Log):** Penyimpanan sesi di `%APPDATA%\RapiDisk\history.json`, filter jenis aksi, tombol **Salin Log**, buka folder konfigurasi, serta tampilan total kumulatif ruang dihemat di Hero Card Dasbor.
  3. **Release Build & QA Akhir:** Optimasi profil release (`Cargo.toml` — LTO, strip, target ukuran < 15 MB), pengujian end-to-end seluruh 5 tab pada `rapidisk.exe` final.
- **Kriteria Selesai (*Definition of Done*):**
  - `cargo test` & `cargo build --release` lulus bersih.
  - Binary `rapidisk.exe` < 15 MB, seluruh 5 tab berfungsi mulus, dan semua riwayat tersimpan rapi di `%APPDATA%\RapiDisk\`.
