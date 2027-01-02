# Changelog

Seluruh perubahan penting pada **RapiDisk** dicatat di berkas ini.

Format mengacu pada [Keep a Changelog](https://keepachangelog.com/id/1.1.0/) dan penomoran versi mengikuti [Semantic Versioning](https://semver.org/).

---

## [Unreleased]

---

## [1.8.1] - 2027-01-02

### Diubah
- **Optimasi Kecepatan Pengosongan & Pembersihan Mode Recycle Bin (10×–50× Lebih Cepat):**
  - **Pengosongan Recycle Bin Paralel Multi-Thread:** Menghapus isi `X:\$Recycle.Bin\<SID-pengguna>\` secara paralel hingga 8 core CPU (aman hanya menyentuh Recycle Bin pengguna aktif, mempertahankan `desktop.ini`, melepas atribut `READONLY`, anti-junction, diakhiri sinkronisasi cepat `SHEmptyRecycleBinW`), lengkap dengan progres real-time per-file dan tombol **Batal** di kartu Recycle Bin Tab Pemeliharaan.
  - **Pembersihan Mode Recycle Bin per-Subfolder (*O(1) NTFS Rename*) & *Binary-Split Batch*:** Subfolder cache yang bersih dari file terkunci/whitelist/reparse kini dipindahkan utuh sebagai 1 unit folder alih-alih ribuan file individual, dengan ukuran batch adaptif 128 unit dan *binary-split fallback* jika mendadak ada file terkunci.

---

## [1.8.0] - 2027-01-02

### Ditambahkan
- **Changelog Terstruktur di Pemberitahuan Update:**
  - Notifikasi **Toast**, **Banner Update**, dan **Modal Pembaruan** kini otomatis menampilkan sorotan & daftar lengkap perubahan dari `CHANGELOG.md` (termasuk seluruh versi antara versi terpasang hingga versi terbaru) dengan badge kategori berwarna (**Ditambahkan**, **Diubah**, **Diperbaiki**, **Keamanan**), tipografi judul tebal rapi tanpa sintaks Markdown mentah, serta tampilan changelog versi saat ini ketika sudah menggunakan versi terbaru.
  - Workflow GitHub Actions (`release.yml`) otomatis mengekstrak bagian versi terkait dari `CHANGELOG.md` sebagai catatan resmi GitHub Releases.
- **Progres Pembersihan & Pengosongan Recycle Bin Live:**
  - Progress bar ringkas langsung di bar footer bawah **Tab Pembersih** untuk aksi **Bersihkan (Recycle Bin)**, **Hapus Permanen**, **Simulasi (Dry-Run)**, dan **Pindai Target**, menampilkan persentase, nama target aktif, jumlah file, dan ukuran yang sudah diproses tanpa menggeser layout daftar target.
  - Tombol **Batal** (*graceful cancel*) di samping progress bar untuk menghentikan pembersihan/pemindaian secara aman di tengah proses sambil tetap menampilkan modal ringkasan hasil parsial dan mencatatnya ke Riwayat.
  - Progres asinkron inline pada kartu **Recycle Bin Windows** di **Tab Pemeliharaan** (mengosongkan per drive + polling `SHQueryRecycleBinW` di latar belakang sehingga UI tetap responsif) serta badge persentase live pada item **Pembersih** & **Pemeliharaan** di sidebar kiri saat berpindah tab.

### Diubah
- **Warna Titik & Segmen Grafik Suhu Sesuai Status:** Titik pada grafik **Log Suhu Drive** (dan mini-sparkline Dasbor) hanya ditempatkan saat terjadi perubahan suhu (`Δ ≠ 0`) serta di titik ujung terbaru agar garis datar tetap bersih, dan otomatis diwarnai sesuai status suhu (**Normal** hijau, **Hangat** kuning/amber, **Panas** merah), lengkap dengan highlight *hover crosshair*, legenda status suhu, dan garis panduan putus-putus ambang **Hangat** & **Panas**.

### Diperbaiki
- **Zona Waktu Lokal pada Log Suhu & Riwayat:** Mengonversi tampilan tanggal/jam dari UTC menjadi **waktu lokal Windows** (`SystemTimeToTzSpecificLocalTime`) di seluruh aplikasi (`YYYY-MM-DD HH:MM` di Riwayat/Preview/Duplikat, serta presisi detik `YYYY-MM-DD HH:MM:SS` dan label sumbu grafik `HH:MM:SS` pada Log Suhu Drive).

---

## [1.7.0] - 2027-01-02

### Ditambahkan
- **Log & Grafik Pemantauan Kenaikan Suhu Drive:**
  - Perekaman suhu disk fisik kontinu di latar belakang setiap **5 detik lintas semua tab** saat Mode Admin aktif (sehingga kenaikan suhu selama **Salin Cepat**, **File Duplikat**, dan **Analisis Disk** ikut terekam penuh) dengan penyimpanan rolling 24 jam (maks. 2.000 sampel/disk) ke `%APPDATA%\RapiDisk\temp_log.json` yang ditulis berkala tiap 30 detik & saat aplikasi ditutup.
  - **Mini-Sparkline & Min/Maks pada Kartu Drive Dasbor:** Menampilkan kurva tren suhu live, nilai Min/Maks 1 jam terakhir, dan delta kenaikan 1 menit (`+4°`); mengeklik grafik mini atau badge suhu langsung membuka grafik detail disk terkait.
  - **Sub-Tab "Log Suhu Drive" di Tab Riwayat & Log:** Grafik garis multi-disk interaktif (*hover crosshair* per waktu + garis ambang batas Panas), filter disk & rentang waktu (*15 Menit / 1 Jam / 6 Jam / 24 Jam*), 4 KPI (*Saat Ini*, *Minimum*, *Rata-Rata*, *Puncak*), tabel catatan log dengan filter *"Hanya saat suhu berubah (`Δ ≠ 0`)"*, serta tombol **Ekspor CSV**, **Salin Log**, dan **Bersihkan**.
  - **Peringatan Lonjakan Suhu Cepat:** Notifikasi Toast otomatis apabila suhu disk naik `≥ 8 °C` dalam 1 menit (dengan *cooldown* 5 menit per disk fisik).

---

## [1.6.0] - 2027-01-01

### Ditambahkan
- **Integrasi Salin Cepat ke Menu Klik Kanan Windows Explorer:**
  - Submenu rapi **`RapiDisk ▸`** berikon RapiDisk pada menu klik kanan Windows Explorer (via `HKCU\Software\Classes`, **tanpa perlu Admin**, 0 DLL injeksi, 0 crate eksternal): **`Salin Cepat dengan RapiDisk`** & **`Pindah Cepat dengan RapiDisk`** pada file/folder, serta **`Tempel dengan RapiDisk (Salin Cepat)`** pada folder/area kosong/drive.
  - **Tempel Cepat Otomatis dari Clipboard:** Membaca daftar file/folder dari Clipboard Windows (`CF_HDROP`) beserta deteksi otomatis **`Ctrl+C` (Salin)** vs **`Ctrl+X` (Pindah)** (`Preferred DropEffect`), mengisi tujuan otomatis, lalu langsung memulai transfer.
  - **Single-Instance & Multi-File Named Pipe IPC:** Memilih banyak file sekaligus di Explorer hanya membuka **1 jendela RapiDisk** dan menggabungkan semua berkas ke satu antrean rapi.
  - Tombol toggle 1-klik **Pasang / Perbarui Path / Hapus dari Explorer** langsung di Tab **Salin Cepat** (cocok untuk Portable & Installer) + opsi centang di Installer **Inno Setup** (dibersihkan otomatis saat uninstall).
- **Tab "File Duplikat" (*Duplicate Files Finder* — `Ctrl+4`):**
  - Mesin deteksi duplikat **3-tahap akurat 100% berkecepatan tinggi** berbasis Pure Rust + Win32 API (*Tahap 1* enumerasi paralel multi-core `FindFirstFileExW` *zero-allocation* & pengelompokan ukuran identik → *Tahap 2* Pre-Hash 2-lapis ultra-ringan `4 KB` awal + cek **anti-hardlink NTFS** inline pada *file handle* yang sama → `4 KB` tengah/akhir khusus kolisi → *Tahap 3* Full **SHA-256 berakselerasi hardware** via Windows CNG `bcrypt.dll` SHA-NI/AVX2 + `FILE_FLAG_SEQUENTIAL_SCAN` + buffer 1 MB; 0 crate eksternal tambahan).
  - Mendukung pemindaian multi-folder & lintas drive sekaligus (Drive Pills, `+ Tambah Folder`, **Drag & Drop** folder dari Explorer, serta tombol pintas **Cari Duplikat** langsung dari Tab Analisis Disk), filter **Ukuran Minimum** (default `≥ 100 KB`), **Kategori File** (*Foto*, *Video*, *Dokumen*, *Arsip/Installer*, *Audio*), serta opsi cepat **Lewati folder dev** (`node_modules`, `.git`, `target`, `.venv`).
  - **Smart Auto-Select multi-aturan** (*Pertahankan Terlama*, *Pertahankan Terbaru*, *Pertahankan Path Terpendek*) dengan guard keamanan wajib menyisakan minimal 1 salinan asli per grup + badge peringatan bila seluruh salinan dalam grup dicentang.
  - Terintegrasi dengan panel **File Preview** (foto/video/teks + Lightbox), navigasi keyboard penuh (`↑`/`↓`, `Shift+↑/↓`, `Shift+Klik`, `Home`/`End` + *auto-scroll* & **Live Preview**, `Space`, `Ctrl+A` Smart Select aman, `Enter` Preview/Lightbox & konfirmasi Recycle Bin, `Delete`, `←`/`→`, `F5`, `Esc`), tombol **Explorer**, mode hapus default **Recycle Bin** + opsi **Hapus Permanen** dengan modal konfirmasi ganda, serta pencatatan ke `Riwayat & Log` (`Hapus Duplikat`).
- **Pintasan Keyboard Lengkap Lintas Seluruh 7 Tab:**
  - **Tab Pembersih:** Navigasi fokus target (`↑`/`↓`, `Home`/`End`), centang target (`Space`), *expand/collapse* sub-lokasi (`Enter`/`←`/`→`), pilih/batal pilih semua target berisi (`Ctrl+A`), serta `Esc`.
  - **Tab Salin Cepat:** Navigasi antrean sumber (`↑`/`↓`, `Home`/`End`), hapus item antrean (`Delete`/`Backspace`), serta Jeda/Lanjutkan transfer (`Space`).
  - **Semua Tab (Dasbor, Pemeliharaan, Riwayat & Global):** Scroll halaman halus via `↑`/`↓`, `Home`/`End`, dan `PageUp`/`PageDown` + pembaruan Modal Panduan Pintasan (`?` / `F1`).

### Diperbaiki
- **Pembacaan Suhu SSD NVMe (`C:`, `F:`, dll.) di Dasbor:** Memperbaiki konstanta `StorageDeviceTemperatureProperty` dari `49` (yang merupakan `StorageAdapterProtocolSpecificProperty`) menjadi **`52`** sesuai `winioctl.h` (plus fallback `StorageAdapterTemperatureProperty = 51`), serta menambahkan **Tier 2 fallback NVMe SMART / Health Information Log (`Log Page 0x02`)** agar seluruh SSD NVMe (`stornvme.sys`) menampilkan suhu & ambang sensor secara akurat.

---

## [1.5.0] - 2026-12-29

### Ditambahkan
- **Informasi Suhu Disk Real-Time di Menu Dasbor:**
  - Pembacaan sensor suhu disk fisik 100% Pure Rust + Win32 IOCTL (`IOCTL_STORAGE_QUERY_PROPERTY` / `StorageDeviceTemperatureProperty` untuk NVMe/SATA modern dengan fallback `SMART_RCV_DRIVE_DATA` untuk SATA HDD/SSD lawas, tanpa dependensi eksternal maupun proses PowerShell/WMI), lengkap dengan deduplikasi per `PhysicalDriveN` untuk partisi dalam satu disk fisik.
  - Badge pill suhu berikon termometer vektor (`38 °C`) dengan warna status (*Normal / Hangat / Panas* mengikuti ambang batas bawaan sensor disk + fallback standar `< 48 °C` / `48–59 °C` / `≥ 60 °C`) dan tooltip detail hardware (model disk, `PhysicalDriveN`, tipe bus `NVMe`/`SATA`/`USB`, sensor tambahan, & ambang batas).
  - Pada **Mode Standar**, tampil badge klik-able **Suhu (Admin)** untuk eskalasi cepat ke Mode Admin (UAC); pada **Mode Admin**, suhu diperbarui otomatis tiap **5 detik** khusus di Tab Dasbor disertai notifikasi Toast peringatan 1× per sesi bila ada disk bersuhu panas.
- **Notifikasi & Pemasang Pembaruan Otomatis Dalam Aplikasi (*In-App Updater*):**
  - Pemeriksaan rilis otomatis non-blocking di latar belakang saat startup melalui API native Windows **WinHTTP** (`winhttp.dll`, 0 dependensi eksternal tambahan, HTTPS-only) terhadap GitHub Releases terbaru, dengan perbandingan SemVer terhadap versi aplikasi terpasang dan *silent fallback* saat perangkat offline.
  - Notifikasi terintegrasi di dalam aplikasi: Toast notifikasi, banner pembaruan ringkas di bagian atas konten, badge pill **Update vX.Y.Z** di Sidebar, serta label versi yang dapat diklik untuk memeriksa pembaruan secara manual kapan saja.
  - **Modal Pembaruan RapiDisk** berisi perbandingan versi, ukuran installer, catatan rilis (*release notes*) yang dapat digulir, tombol **Unduh & Pasang Sekarang** dengan progress bar live & tombol batal, tombol **Buka di GitHub**, opsi **Lewati Versi Ini**, serta preferensi **Cek pembaruan otomatis saat aplikasi dibuka** di `config.json`.
  - **Verifikasi Integritas SHA-256** (Pure Rust FIPS 180-4) terhadap `SHA256SUMS.txt` sebelum meluncurkan installer resmi Inno Setup dari `%TEMP%\RapiDisk-Update\`; berkas otomatis dibatalkan & dihapus jika hash tidak cocok.

---

## [1.4.0] - 2026-12-27

### Ditambahkan
- **Tab "Salin Cepat" (Fast Copy & Move Engine — `Ctrl+4`):**
  - Mesin transfer berkecepatan tinggi berbasis Pure Rust + Win32 API: *double-buffered 8 MB pipeline* + pra-alokasi ukuran NTFS + `FILE_FLAG_SEQUENTIAL_SCAN` untuk file besar (`>= 16 MB`), worker pool multi-thread adaptif (*Auto / 2 / 4 / 8 / 12* thread) dengan buffer reusable untuk ribuan file kecil, *Instant Move* (`< 5 ms`) dalam satu partisi, serta pelestarian timestamp asli (`SetFileTime`).
  - Mendukung *Drag & Drop* file/folder dari Windows Explorer, pemilih multi-file native (`GetOpenFileNameW`), pengiriman langsung item terpilih dari Analisis Disk lewat tombol **Salin / Pindah (N)**, 4 kebijakan konflik (*Smart Skip*, *Timpa Semua*, *Lewati Ada*, *Ganti Nama*), opsi **Verifikasi Integritas (Checksum)**, kontrol **Jeda / Lanjutkan / Batal**, grafik sparkline kecepatan live (`MB/s`) & ETA, *graceful skip* dengan tombol **Coba Ulang yang Gagal**, serta pencatatan ke `Riwayat & Log`.

---

## [1.3.0] - 2026-12-27

### Ditambahkan
- **Pembersih Dinamis Berbasis Hasil Temuan Scan & Kartu Expandable per Lokasi:**
  - Deteksi dinamis lintas PC pada setiap pemindaian: memindai otomatis folder pembaruan `*-updater` & `SquirrelTemp` di `%LOCALAPPDATA%`, cache GPU sesuai vendor yang terpasang (**NVIDIA**, **AMD**, **Intel**, **DirectX**), developer caches (**npm**, **pnpm**, **pip**, **Yarn**, **uv**, **NuGet**, **Go**, **Bun**, **Gradle**), browser (**Chrome**, **Edge**, **Brave**, **Opera / Opera GX**, **Vivaldi**, **Mozilla Firefox `cache2`**), serta cache aplikasi desktop populer (**Adobe**, **Discord**, **Spotify**, **VS Code**, **Steam**, **CapCut**) lengkap dengan deteksi proses aktif.
  - Setiap kartu target kini dapat di-expand (ikon chevron vektor tajam atau klik pill `N lokasi`) untuk melihat rincian tiap folder temuan beserta ukuran, jumlah file, tombol **Buka**, serta **checkbox terpisah per sub-lokasi** dengan indikator `Sebagian (M/N)` dan pembungkusan teks responsif.

### Diubah
- **Optimasi Pemakaian RAM Analisis Disk (Tanpa Duplikasi Cache & Pembersihan Otomatis Cache Flat):**
  - Menghilangkan duplikasi pohon file (`DiskNode`) antara hasil aktif dan `scan_cache` dengan memindahkan kepemilikan (*move*, tanpa `.clone()`) saat berpindah drive, melepas pohon lama sebelum memindai ulang drive yang sama, memangkas kapasitas berlebih `Vec` pada folder besar, serta membatasi cache hingga 3 drive (1 aktif + maks. 2 non-aktif).
  - Mengoptimalkan sub-tab **Semua File — Flat**: menghapus penyimpanan `norm_path` per entri, membagikan `rel_dir` lewat `Arc<str>` antar-file dalam folder yang sama, menyaring file secara *single-pass* selama traversal, serta otomatis melepas buffer cache Flat (`clear` + lepas kapasitas) saat keluar dari sub-tab Flat, berpindah folder, atau berpindah ke tab lain.
- **Penyaringan Target Kosong (`0 B`) & Urutan Terbesar di Menu Pembersih:** Target kosong (`0 B / 0 file`) disembunyikan secara default agar fokus pada item berisi dan diurutkan dari terbesar ke terkecil, lengkap dengan bar ringkasan & tombol **"Tampilkan target kosong (N)"**. Target Kustom selalu tampil, Grup Sistem tetap tampil di Mode Standar, dan hanya target/sub-lokasi Aman berisi (`> 0 B`) yang otomatis dicentang.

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

[Unreleased]: https://github.com/reksipangkey/RapiDisk/compare/v1.8.1...HEAD
[1.8.1]: https://github.com/reksipangkey/RapiDisk/compare/v1.8.0...v1.8.1
[1.8.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.7.0...v1.8.0
[1.7.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.6.0...v1.7.0
[1.6.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.5.0...v1.6.0
[1.5.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.4.0...v1.5.0
[1.4.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/reksipangkey/RapiDisk/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/reksipangkey/RapiDisk/releases/tag/v1.0.0
