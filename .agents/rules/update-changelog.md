---
trigger: always_on
description: Wajib memperbarui CHANGELOG.md secara otomatis setiap kali ada perubahan fitur, perbaikan bug, atau perubahan perilaku pada proyek RapiDisk.
---

# Aturan Pembaruan `CHANGELOG.md`

Setiap kali melakukan perubahan pada proyek **RapiDisk** (fitur baru, peningkatan UI/UX, optimasi performa, perbaikan bug, perubahan keamanan/guardrail, atau perubahan build/distribusi), **wajib memperbarui `CHANGELOG.md`** sebelum menyelesaikan tugas.

## Ketentuan Penulisan

1. **Selalu tambahkan di bawah `## [Unreleased]`:**
   - Jika bagian `## [Unreleased]` belum ada di bagian paling atas `CHANGELOG.md`, buat terlebih dahulu tepat di atas rilis terbaru.
   - Jangan mengubah isi rilis yang sudah ditag (`[1.0.0]`, `[1.1.0]`, dst.), kecuali untuk memperbaiki kesalahan ketik fatal.
2. **Gunakan format Keep a Changelog (Bahasa Indonesia):**
   Kelompokkan entri pada subbagian yang sesuai (tambahkan hanya subbagian yang terpakai):
   - `### Ditambahkan` — untuk fitur baru.
   - `### Diubah` — untuk perubahan perilaku, UI/UX, atau optimasi pada fitur yang sudah ada.
   - `### Diperbaiki` — untuk perbaikan bug.
   - `### Dihapus` — untuk fitur atau komponen yang dihapus.
   - `### Keamanan` — untuk perubahan terkait guardrail, proteksi path, atau izin sistem.
3. **Ringkas, jelas, dan bebas informasi pribadi:**
   - Tulis deskripsi dari sudut pandang pengguna/pengembang secara ringkas dan akurat.
   - Jangan pernah menuliskan path lokal pribadi atau username mesin di dalam `CHANGELOG.md`.
4. **Prosedur saat merilis versi baru (`vX.Y.Z`):**
   - Pindahkan seluruh entri dari `## [Unreleased]` ke bagian baru `## [X.Y.Z] - YYYY-MM-DD`.
   - Pertahankan bagian `## [Unreleased]` (kosong) di bagian atas untuk perubahan berikutnya.
   - Perbarui tautan perbandingan versi (`[Unreleased]` dan `[X.Y.Z]`) di bagian bawah `CHANGELOG.md`.
5. **Pengecualian:**
   - Pertanyaan baca-saja, riset tanpa perubahan kode, atau eksperimen yang dibatalkan tidak perlu dicatat di `CHANGELOG.md`.
