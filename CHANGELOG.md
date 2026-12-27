# Changelog

Seluruh perubahan penting pada **RapiDisk** dicatat di berkas ini.

Format mengacu pada [Keep a Changelog](https://keepachangelog.com/id/1.1.0/) dan penomoran versi mengikuti [Semantic Versioning](https://semver.org/).

---

## [Unreleased]

---

## [1.2.0] - 2026-12-27

### Ditambahkan
- **Sub-Tab "Semua File — Flat" di Analisis Disk:**
  - Menampilkan seluruh file dari folder aktif beserta semua subfoldernya dalam satu daftar rata tanpa folder agar file di dalam subfolder dapat dilihat, dipilih massal, dan dihapus langsung tanpa berpindah-pindah folder.
  - Dilengkapi search bar kustom (ikon pencarian, lebar dinamis bebas tumpang-tindih, tombol hapus `×` inline), filter kategori (*Semua*, *Foto*, *Video*, *Arsip/Installer*, *Lainnya*), pilihan urutan (*Terbesar*, *Terkecil*, *Nama A–Z*), path relatif subfolder dengan tooltip path lengkap, serta cache daftar terurut + paginasi bertahap 200 item (**Muat 200 file lagi**) untuk menjaga 60 FPS pada folder besar.
  - Terintegrasi penuh dengan multi-seleksi checkbox (`Shift+Klik`), navigasi keyboard (`↑`/`↓`, `Space`, `Enter`, `Delete`, `Ctrl+A`), **Live Preview**, serta guardrail proteksi sistem dan whitelist.
- **Sistem Pintasan Keyboard Lengkap & Modal Panduan (`?` / `F1`):**
  - **Analisis Disk (Ranked Bars & File Terbesar):** Navigasi kursor fokus baris (`↑`/`↓`, `Home`/`End`) dengan *auto-scroll* dan **Live Preview** otomatis saat panel pratinjau terbuka, seleksi rentang (`Shift+↑`/`↓`), centang item (`Space`), *drill-down* folder / buka Preview & Lightbox (`Enter`), naik satu level folder (`Backspace`), pilih semua (`Ctrl+A`), navigasi file pratinjau (`←`/`→`), hapus aman lewat modal konfirmasi Recycle Bin (`Delete` → `Enter`), serta pembatalan bertingkat (`Esc`).
  - **Pintasan Global & Modal:** Pindah antar 5 tab dengan `Ctrl+1` s.d. `Ctrl+5`, pindai ulang kontekstual dengan `F5` (*Pindai Folder Ini* / *Pindai Drive* / *Pindai Semua*), serta `Esc` pada modal konfirmasi dan laporan.
  - **Modal Panduan Pintasan:** Dapat dibuka kapan saja lewat tombol **`?`**, **`F1`**, atau tombol **`?`** ringkas di footer Sidebar. Seluruh pintasan otomatis nonaktif saat mengetik di kotak input teks.

### Diperbaiki
- **Tombol Explorer pada Path Berspasi / Karakter Khusus:** Mengganti pemanggilan argumen CLI `explorer.exe /select,...` yang terpotong tanda kutip saat path mengandung spasi (sehingga membuka *Documents*) menjadi Win32 Shell API `SHOpenFolderAndSelectItems` (dengan fallback `raw_arg`), sehingga Explorer kini selalu membuka folder tempat file berada dan langsung menyorot filenya.

---

## [1.1.0] - 2026-12-27

### Ditambahkan
- **Optimasi Scanner Disk (Win32 Fast Scan, In-Place Subtree Rescan & Cache Drive):**
  - Enumerasi direktori berbasis Win32 `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH` + dukungan *long path* `\\?\`), pemanggilan `GetCompressedFileSizeW` selektif hanya untuk file *sparse/compressed*, serta *parallel fan-out* hingga kedalaman 2.
  - Tombol kontekstual **Pindai Folder Ini** (*in-place subtree rescan*) untuk memperbarui folder yang sedang dibuka beserta agregat induk dan daftar file > 250 MB secara instan tanpa memindai ulang seluruh drive.
  - **Cache hasil scan per-drive** di memori (hingga 6 drive) dengan indikator titik hijau pada *Drive Pills* untuk perpindahan antar-drive secara instan.
- **Animasi Dasbor (*Dashboard Entrance Animations*):**
  - Animasi *sweep* melingkar halus pada Donut Gauge drive (`ease_out_cubic`, 650 ms dengan *stagger* bertahap), animasi *count-up* angka KPI, serta animasi bar komposisi kategori pada Hero Card.
- **Animasi Analisis Disk (*Treemap & Ranked Bars*):**
  - Animasi *Zoom-Pop* halus (`86% → 100%`) disertai *fade-in* dan *stagger* terbesar-ke-terkecil pada kotak Squarified Treemap, efek *hover glow* halus, serta *sweep* bar horizontal pada daftar **Ranked Bars** dan **File Terbesar > 250 MB**.
  - Sistem repaint otomatis berhenti segera setelah animasi selesai (0% CPU saat diam).
- **Multi-Seleksi (*Selection*) pada Ranked Bars & File Terbesar:**
  - Checkbox per baris (otomatis nonaktif untuk path sistem/whitelist lengkap dengan tooltip alasan proteksi) dan dukungan **Shift+Klik** untuk memilih rentang baris sekaligus.
  - Toolbar seleksi berisi tombol **Pilih Semua / Batal Pilih**, ringkasan jumlah item dan total ukuran terpilih, pintasan **`Esc`** untuk membatalkan pilihan, modal konfirmasi hapus massal, serta eksekusi pemindahan ke Recycle Bin di worker thread latar belakang.

### Diperbaiki
- **Pengosongan Recycle Bin Windows:** Menambahkan inisialisasi COM (`CoInitializeEx` / `CoUninitialize`) pada worker thread serta mekanisme *fallback* per-drive sehingga pengosongan Recycle Bin berjalan andal dan melaporkan selisih ruang yang dibebaskan secara akurat.
- **Posisi Folder Tetap Setelah Menghapus di Analisis Disk:** Memperbaiki navigasi setelah penghapusan file/folder pada tab Analisis Disk agar tetap bertahan di folder yang sedang dibuka (mencocokkan ulang path ternormalisasi setelah pengurutan ulang `children`) alih-alih berpindah ke folder lain.

---

## [1.0.0] - 2026-12-25

### Ditambahkan
- **Dasbor Drive (*Overview*):** Pemantauan ruang disk real-time seluruh drive lokal/USB dengan Donut Gauge, indikator kesehatan (*Sehat* / *Waspada* / *Kritis*), dan Hero Card **Potensi Optimasi** beserta **Total Pernah Dihemat** kumulatif.
- **Pembersih Terkurasi (*Curated Cleaner*):**
  - 4 grup target: **Aman**, **Browser & Kreatif** (multi-profil Chrome/Edge/Brave khusus folder cache + deteksi proses aktif + buka/kosongkan Recycle Bin), **Sistem (Mode Admin / UAC)**, serta **Target Kustom & Whitelist** (`%APPDATA%\RapiDisk\config.json`).
  - Sticky Bottom Action Bar dengan mode **Simulasi (Dry-Run)**, default **Recycle Bin** (`SHFileOperationW` + `FOF_ALLOWUNDO`), *graceful skip* file terkunci, dan opsi **Hapus Permanen** dengan modal konfirmasi ganda.
- **Analisis Disk Visual & File Preview:**
  - Scanner paralel *cancelable*, *sparse-aware*, dan anti-junction (`FILE_ATTRIBUTE_REPARSE_POINT`).
  - **Interactive Squarified Treemap** dengan *drill-down*, breadcrumb navigasi, **Ranked Horizontal Bars**, dan daftar **File Terbesar (> 250 MB)**.
  - Panel **File Preview** (Inspector sisi kanan yang dapat di-resize secara dinamis + **Modal Lightbox**, dekode foto native, thumbnail & metadata video Windows via `IShellItemImageFactory` & `IPropertyStore`, serta navigasi keyboard `←` / `→` / `Esc`).
- **Pemeliharaan Windows & Relokasi Cache:** WinSxS Cleanup (`DISM`) hybrid UAC, Disk Cleanup (`cleanmgr`), Storage Sense, Recycle Bin, cek status Compact OS, auto-relokasi cache `npm` & `pnpm` dengan verifikasi, serta panduan Adobe Media Cache & Google DriveFS.
- **Riwayat & Log Aktivitas:** Pencatatan permanen di `%APPDATA%\RapiDisk\history.json` dengan filter jenis aksi dan tombol **Salin Log**.
- **Distribusi & Otomasi:** Ikon Windows kustom, installer **Inno Setup 6** (`RapiDisk-vX.Y.Z-setup-x64.exe`), binary portabel 1 file `.exe` (< 5 MB), serta workflow **GitHub Actions CI & Release** lengkap dengan `SHA256SUMS.txt`.

[Unreleased]: https://github.com/reksipangkey/RapiDisk/compare/v1.2.0...HEAD
[1.2.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/reksipangkey/RapiDisk/releases/tag/v1.0.0
