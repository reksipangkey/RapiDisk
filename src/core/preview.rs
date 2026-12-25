use crate::core::cleaner::file_size_on_disk;
use crate::core::format::format_system_time;
use crate::core::safety::is_reparse_point;
use crate::core::scanner::is_sparse_file;
use image::imageops::FilterType;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Batas maksimum ukuran file untuk dekode gambar penuh langsung di RAM (50 MB).
const DIRECT_IMAGE_DECODE_MAX_BYTES: u64 = 50 * 1024 * 1024;
/// Dimensi sisi terpanjang maksimum untuk pratinjau/Lightbox agar hemat RAM & tetap tajam.
const MAX_IMAGE_SIDE_PX: u32 = 1600;
/// Ukuran permintaan thumbnail Windows Shell (`IShellItemImageFactory`) untuk video & format eksotis.
const SHELL_THUMB_PX: i32 = 768;
/// Batas baca cuplikan teks ringan (8 KB).
const TEXT_SNIPPET_MAX_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewCategory {
    Image,
    Video,
    Text,
    Other,
}

impl PreviewCategory {
    pub fn label(self) -> &'static str {
        match self {
            PreviewCategory::Image => "Foto",
            PreviewCategory::Video => "Video",
            PreviewCategory::Text => "Teks / Log",
            PreviewCategory::Other => "Berkas",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PreviewImagePixels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PreviewData {
    pub path: PathBuf,
    pub name: String,
    pub extension: String,
    pub category: PreviewCategory,
    pub size_on_disk: u64,
    pub logical_size: u64,
    pub is_sparse: bool,
    pub modified_display: String,
    pub dimensions: Option<(u32, u32)>,
    pub duration_secs: Option<u64>,
    pub image: Option<PreviewImagePixels>,
    pub image_source_note: Option<String>,
    pub text_snippet: Option<String>,
    pub error_note: Option<String>,
}

/// Mengklasifikasikan jenis file berdasarkan ekstensi (case-insensitive).
pub fn classify_extension(path: &Path) -> PreviewCategory {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "ico" | "heic"
        | "heif" | "avif" | "psd" | "svg" | "raw" | "cr2" | "nef" | "arw" | "dng" => {
            PreviewCategory::Image
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" | "flv" | "mpeg" | "mpg"
        | "3gp" | "ts" => PreviewCategory::Video,
        "txt" | "log" | "json" | "md" | "toml" | "xml" | "csv" | "ini" | "cfg" | "yaml"
        | "yml" | "rs" | "py" | "js" | "ts_txt" | "html" | "css" | "bat" | "ps1" | "sh" => {
            PreviewCategory::Text
        }
        _ => PreviewCategory::Other,
    }
}

fn is_direct_image_crate_ext(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "png" | "tif" | "tiff")
}

/// Memuat metadata dan pratinjau file secara aman di background thread.
pub fn load_file_preview(path: &Path) -> PreviewData {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let category = classify_extension(path);

    let mut data = PreviewData {
        path: path.to_path_buf(),
        name,
        extension: extension.clone(),
        category,
        size_on_disk: 0,
        logical_size: 0,
        is_sparse: false,
        modified_display: "-".to_owned(),
        dimensions: None,
        duration_secs: None,
        image: None,
        image_source_note: None,
        text_snippet: None,
        error_note: None,
    };

    if is_reparse_point(path) {
        data.error_note = Some("Item ini adalah symlink/reparse point — pratinjau dilewati.".to_owned());
        return data;
    }

    let Ok(meta) = fs::symlink_metadata(path) else {
        data.error_note = Some("Gagal membaca metadata berkas (mungkin sudah dipindahkan atau terkunci).".to_owned());
        return data;
    };

    data.logical_size = meta.len();
    data.size_on_disk = file_size_on_disk(path, meta.len());
    data.is_sparse = is_sparse_file(data.size_on_disk, data.logical_size);
    if let Ok(modified) = meta.modified() {
        data.modified_display = format_system_time(modified);
    }

    match category {
        PreviewCategory::Image => {
            // Jalur 1: Decode penuh via `image` crate untuk JPG/PNG/TIFF <= 50 MB
            if is_direct_image_crate_ext(&extension)
                && data.logical_size <= DIRECT_IMAGE_DECODE_MAX_BYTES
            {
                if let Some((pixels, orig_dims)) = decode_image_direct(path) {
                    data.dimensions = Some(orig_dims);
                    data.image = Some(pixels);
                    data.image_source_note = Some("Pratinjau Langsung".to_owned());
                    return data;
                }
            }

            // Jalur 2: Fallback Thumbnail Windows Shell (WebP/GIF/BMP/HEIC/PSD/RAW/foto > 50 MB)
            let shell_meta = query_shell_media_metadata(path);
            data.dimensions = shell_meta.dimensions;
            if let Some(pixels) = extract_windows_shell_thumbnail(path, SHELL_THUMB_PX) {
                if data.dimensions.is_none() {
                    data.dimensions = Some((pixels.width as u32, pixels.height as u32));
                }
                data.image = Some(pixels);
                data.image_source_note = Some("Thumbnail Windows".to_owned());
            } else {
                data.error_note = Some(
                    "Pratinjau gambar tidak tersedia untuk format ini. Klik \"Buka di Aplikasi Default\"."
                        .to_owned(),
                );
            }
        }
        PreviewCategory::Video => {
            let shell_meta = query_shell_media_metadata(path);
            data.dimensions = shell_meta.dimensions;
            data.duration_secs = shell_meta.duration_secs;

            if let Some(pixels) = extract_windows_shell_thumbnail(path, SHELL_THUMB_PX) {
                data.image = Some(pixels);
                data.image_source_note = Some("Thumbnail Video Windows".to_owned());
            } else {
                data.error_note = Some(
                    "Thumbnail video belum dibuat Windows untuk codec ini. Gunakan tombol \"Putar Video\"."
                        .to_owned(),
                );
            }
        }
        PreviewCategory::Text => {
            match load_text_snippet(path) {
                Ok(snippet) => data.text_snippet = Some(snippet),
                Err(e) => data.error_note = Some(e),
            }
        }
        PreviewCategory::Other => {
            // Opsional: coba ambil thumbnail Shell (mis. PDF/dokumen jika handler Windows mendukung)
            if let Some(pixels) = extract_windows_shell_thumbnail(path, 512) {
                data.image = Some(pixels);
                data.image_source_note = Some("Thumbnail Windows".to_owned());
            }
        }
    }

    data
}

fn decode_image_direct(path: &Path) -> Option<(PreviewImagePixels, (u32, u32))> {
    let img = image::open(path).ok()?;
    let orig_w = img.width();
    let orig_h = img.height();
    let resized = if orig_w > MAX_IMAGE_SIDE_PX || orig_h > MAX_IMAGE_SIDE_PX {
        img.resize(MAX_IMAGE_SIDE_PX, MAX_IMAGE_SIDE_PX, FilterType::Triangle)
    } else {
        img
    };
    let rgba_img = resized.to_rgba8();
    let width = rgba_img.width() as usize;
    let height = rgba_img.height() as usize;
    Some((
        PreviewImagePixels {
            width,
            height,
            rgba: rgba_img.into_raw(),
        },
        (orig_w, orig_h),
    ))
}

fn load_text_snippet(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Gagal membuka file teks: {e}"))?;
    let mut buf = vec![0u8; TEXT_SNIPPET_MAX_BYTES + 1];
    let n = file
        .read(&mut buf)
        .map_err(|e| format!("Gagal membaca isi file: {e}"))?;
    let truncated = n > TEXT_SNIPPET_MAX_BYTES;
    let slice = &buf[..n.min(TEXT_SNIPPET_MAX_BYTES)];

    // Deteksi kasar berkas biner (banyak byte NUL)
    if slice.iter().filter(|&&b| b == 0).count() > 8 {
        return Err("Berkas terdeteksi berisi data biner, bukan teks polos.".to_owned());
    }

    let mut text = String::from_utf8_lossy(slice).into_owned();
    if truncated {
        text.push_str("\n\n... [dipotong pada 8 KB pertama untuk menjaga performa]");
    }
    Ok(text)
}

#[derive(Default)]
struct ShellMediaMetadata {
    dimensions: Option<(u32, u32)>,
    duration_secs: Option<u64>,
}

/// Mengekstrak thumbnail tajam (video, HEIC, PSD, WebP, PDF, dll.) melalui COM
/// `IShellItemImageFactory::GetImage` bawaan Windows tanpa dependensi FFmpeg.
#[cfg(windows)]
fn extract_windows_shell_thumbnail(path: &Path, max_px: i32) -> Option<PreviewImagePixels> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
    };

    #[repr(C)]
    struct IShellItemImageFactoryVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_image: unsafe extern "system" fn(*mut c_void, SIZE, i32, *mut HBITMAP) -> HRESULT,
    }

    #[repr(C)]
    struct IShellItemImageFactoryRaw {
        vtbl: *const IShellItemImageFactoryVtbl,
    }

    let iid_factory = GUID::from_u128(0xbcc1_8b79_ba16_442f_80c4_8a59c30c463b);
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        let mut factory_ptr: *mut c_void = std::ptr::null_mut();
        let hr = SHCreateItemFromParsingName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &iid_factory,
            &mut factory_ptr,
        );
        if hr < 0 || factory_ptr.is_null() {
            if should_uninit {
                CoUninitialize();
            }
            return None;
        }

        let factory = factory_ptr.cast::<IShellItemImageFactoryRaw>();
        let vtbl = &*(*factory).vtbl;

        let mut hbm: HBITMAP = std::ptr::null_mut();
        let size = SIZE {
            cx: max_px,
            cy: max_px,
        };
        let get_hr = (vtbl.get_image)(
            factory_ptr,
            size,
            SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY,
            &mut hbm,
        );
        (vtbl.release)(factory_ptr);

        if get_hr < 0 || hbm.is_null() {
            if should_uninit {
                CoUninitialize();
            }
            return None;
        }

        let pixels = hbitmap_to_rgba(hbm);
        DeleteObject(hbm.cast());

        if should_uninit {
            CoUninitialize();
        }
        return pixels;

        unsafe fn hbitmap_to_rgba(hbm: HBITMAP) -> Option<PreviewImagePixels> {
            let mut bm: BITMAP = std::mem::zeroed();
            if GetObjectW(hbm.cast(), size_of::<BITMAP>() as i32, (&mut bm as *mut BITMAP).cast())
                == 0
            {
                return None;
            }
            let width = bm.bmWidth;
            let height = bm.bmHeight.abs();
            if width <= 0 || height <= 0 || width > 4096 || height > 4096 {
                return None;
            }

            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // Top-down scanlines
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };

            let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
            let hdc = GetDC(std::ptr::null_mut());
            if hdc.is_null() {
                return None;
            }
            let lines = GetDIBits(
                hdc,
                hbm,
                0,
                height as u32,
                buf.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(std::ptr::null_mut(), hdc);

            if lines == 0 {
                return None;
            }

            // Konversi BGRA -> RGBA dan perbaiki alpha 0 yang umum pada HBITMAP thumbnail video GDI
            let mut all_alpha_zero = true;
            for px in buf.chunks_exact_mut(4) {
                px.swap(0, 2);
                if px[3] != 0 {
                    all_alpha_zero = false;
                }
            }
            if all_alpha_zero {
                for px in buf.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }

            Some(PreviewImagePixels {
                width: width as usize,
                height: height as usize,
                rgba: buf,
            })
        }
    }
}

#[cfg(not(windows))]
fn extract_windows_shell_thumbnail(_path: &Path, _max_px: i32) -> Option<PreviewImagePixels> {
    None
}

/// Membaca metadata durasi & resolusi media (video/foto) via Win32 `IPropertyStore`.
#[cfg(windows)]
fn query_shell_media_metadata(path: &Path) -> ShellMediaMetadata {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::System::Variant::{VT_I4, VT_I8, VT_UI4, VT_UI8};
    use windows_sys::Win32::UI::Shell::PropertiesSystem::{
        SHGetPropertyStoreFromParsingName, GPS_DEFAULT, PROPERTYKEY,
    };

    #[repr(C)]
    struct IPropertyStoreVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PROPERTYKEY) -> HRESULT,
        get_value: unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut PROPVARIANT) -> HRESULT,
    }

    #[repr(C)]
    struct IPropertyStoreRaw {
        vtbl: *const IPropertyStoreVtbl,
    }

    let iid_prop_store = GUID::from_u128(0x886d_8eeb_8cf2_4446_8d02_cdba1dbdcf99);
    let pkey_duration = PROPERTYKEY {
        fmtid: GUID::from_u128(0x6444_0490_4c8b_11d1_8b70_080036b11a03),
        pid: 3,
    };
    let pkey_video_w = PROPERTYKEY {
        fmtid: GUID::from_u128(0x6444_0491_4c8b_11d1_8b70_080036b11a03),
        pid: 3,
    };
    let pkey_video_h = PROPERTYKEY {
        fmtid: GUID::from_u128(0x6444_0491_4c8b_11d1_8b70_080036b11a03),
        pid: 4,
    };
    let pkey_image_w = PROPERTYKEY {
        fmtid: GUID::from_u128(0x6444_048f_4c8b_11d1_8b70_080036b11a03),
        pid: 3,
    };
    let pkey_image_h = PROPERTYKEY {
        fmtid: GUID::from_u128(0x6444_048f_4c8b_11d1_8b70_080036b11a03),
        pid: 4,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut out = ShellMediaMetadata::default();

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        let mut store_ptr: *mut c_void = std::ptr::null_mut();
        let hr = SHGetPropertyStoreFromParsingName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            GPS_DEFAULT,
            &iid_prop_store,
            &mut store_ptr,
        );
        if hr < 0 || store_ptr.is_null() {
            if should_uninit {
                CoUninitialize();
            }
            return out;
        }

        let store = store_ptr.cast::<IPropertyStoreRaw>();
        let vtbl = &*(*store).vtbl;

        let read_u64 = |key: &PROPERTYKEY| -> Option<u64> {
            let mut pv: PROPVARIANT = std::mem::zeroed();
            if (vtbl.get_value)(store_ptr, key, &mut pv) < 0 {
                return None;
            }
            let vt = pv.Anonymous.Anonymous.vt;
            let val = if vt == VT_UI8 {
                Some(pv.Anonymous.Anonymous.Anonymous.uhVal)
            } else if vt == VT_UI4 {
                Some(pv.Anonymous.Anonymous.Anonymous.ulVal as u64)
            } else if vt == VT_I8 {
                let v = pv.Anonymous.Anonymous.Anonymous.hVal;
                (v >= 0).then_some(v as u64)
            } else if vt == VT_I4 {
                let v = pv.Anonymous.Anonymous.Anonymous.lVal;
                (v >= 0).then_some(v as u64)
            } else {
                None
            };
            let _ = PropVariantClear(&mut pv);
            val
        };

        // Durasi dalam unit 100-nanodetik -> detik
        if let Some(raw_100ns) = read_u64(&pkey_duration) {
            let secs = raw_100ns / 10_000_000;
            if secs > 0 {
                out.duration_secs = Some(secs);
            }
        }

        let w = read_u64(&pkey_video_w).or_else(|| read_u64(&pkey_image_w));
        let h = read_u64(&pkey_video_h).or_else(|| read_u64(&pkey_image_h));
        if let (Some(w), Some(h)) = (w, h) {
            if w > 0 && h > 0 {
                out.dimensions = Some((w as u32, h as u32));
            }
        }

        (vtbl.release)(store_ptr);
        if should_uninit {
            CoUninitialize();
        }
    }

    out
}

#[cfg(not(windows))]
fn query_shell_media_metadata(_path: &Path) -> ShellMediaMetadata {
    ShellMediaMetadata::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_file_path(ext: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rapidisk_preview_{nanos}.{ext}"))
    }

    #[test]
    fn test_classify_extensions() {
        assert_eq!(classify_extension(Path::new("photo.JPG")), PreviewCategory::Image);
        assert_eq!(classify_extension(Path::new("banner.png")), PreviewCategory::Image);
        assert_eq!(classify_extension(Path::new("anim.webp")), PreviewCategory::Image);
        assert_eq!(classify_extension(Path::new("iphone.heic")), PreviewCategory::Image);
        assert_eq!(classify_extension(Path::new("clip.mp4")), PreviewCategory::Video);
        assert_eq!(classify_extension(Path::new("movie.MKV")), PreviewCategory::Video);
        assert_eq!(classify_extension(Path::new("screen.mov")), PreviewCategory::Video);
        assert_eq!(classify_extension(Path::new("notes.txt")), PreviewCategory::Text);
        assert_eq!(classify_extension(Path::new("app.log")), PreviewCategory::Text);
        assert_eq!(classify_extension(Path::new("archive.zip")), PreviewCategory::Other);
    }

    #[test]
    fn test_load_png_image_preview_and_downscale() {
        let path = make_temp_file_path("png");
        let img = image::RgbaImage::from_fn(2000, 1000, |x, y| {
            image::Rgba([(x % 255) as u8, (y % 255) as u8, 180, 255])
        });
        img.save(&path).unwrap();

        let data = load_file_preview(&path);
        assert_eq!(data.category, PreviewCategory::Image);
        assert_eq!(data.dimensions, Some((2000, 1000)));
        let pixels = data.image.expect("Harus menghasilkan buffer RGBA");
        assert_eq!(pixels.width, 1600);
        assert_eq!(pixels.height, 800);
        assert_eq!(pixels.rgba.len(), 1600 * 800 * 4);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_load_text_snippet_truncates_safely() {
        let path = make_temp_file_path("log");
        let big_text = "RapiDisk log line — halo dunia 🚀\n".repeat(600);
        assert!(big_text.len() > TEXT_SNIPPET_MAX_BYTES);
        fs::write(&path, big_text).unwrap();

        let data = load_file_preview(&path);
        assert_eq!(data.category, PreviewCategory::Text);
        let snippet = data.text_snippet.expect("Cuplikan teks harus tersedia");
        assert!(snippet.contains("RapiDisk log line"));
        assert!(snippet.contains("dipotong pada 8 KB"));

        let _ = fs::remove_file(&path);
    }
}
