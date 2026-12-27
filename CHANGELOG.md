# Changelog

Seluruh perubahan penting pada **RapiDisk** dicatat di berkas ini.

Format mengacu pada [Keep a Changelog](https://keepachangelog.com/id/1.1.0/) dan penomoran versi mengikuti [Semantic Versioning](https://semver.org/).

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

[1.1.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/reksipangkey/RapiDisk/releases/tag/v1.0.0
