/// Mengaktifkan Native Windows 11 Dark Titlebar via Win32 `DwmSetWindowAttribute`
/// agar warna titlebar menyatu dengan kanvas obsidian `#0B0D12`.
#[cfg(windows)]
pub fn apply_dark_titlebar(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
    };

    let Ok(window_handle) = cc.window_handle() else {
        return;
    };

    let RawWindowHandle::Win32(win32) = window_handle.as_raw() else {
        return;
    };

    let hwnd = win32.hwnd.get() as *mut c_void;

    unsafe {
        // Aktifkan Immersive Dark Mode (Windows 10 20H1+ & Windows 11)
        let dark_mode: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_mode as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        );

        // Warna caption: #0B0D12 dalam format COLORREF (0x00BBGGRR)
        let caption_color: u32 = 0x0012_0D0B;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            (&caption_color as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );

        // Warna teks titlebar: #F1F5F9 dalam format COLORREF (0x00BBGGRR)
        let text_color: u32 = 0x00F9_F5F1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR as u32,
            (&text_color as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );

        // Warna border jendela: #1F2636 dalam format COLORREF (0x00BBGGRR)
        let border_color: u32 = 0x0036_261F;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&border_color as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_dark_titlebar(_cc: &eframe::CreationContext<'_>) {}
