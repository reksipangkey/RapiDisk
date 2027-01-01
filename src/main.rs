#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod core;
mod ui;

use app::RapiDiskApp;
use core::shell_integration::{
    install_explorer_menu, parse_process_cli_args, send_command_to_pipe,
    try_acquire_single_instance, uninstall_explorer_menu, CliLaunchCommand, DEFAULT_IPC_PIPE_NAME,
};
use eframe::egui;
use std::sync::Arc;

pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/rapidisk.png");

fn main() -> eframe::Result<()> {
    let initial_cmd = parse_process_cli_args();

    // Perintah senyap untuk Installer / Uninstaller Inno Setup (tanpa membuka jendela GUI)
    match &initial_cmd {
        CliLaunchCommand::InstallShellSilent => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = install_explorer_menu(&exe);
            }
            return Ok(());
        }
        CliLaunchCommand::UninstallShellSilent => {
            let _ = uninstall_explorer_menu();
            return Ok(());
        }
        _ => {}
    }

    let is_admin_relaunch = std::env::args()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--relaunch-admin"));

    // Single-Instance IPC: jika RapiDisk sudah berjalan, teruskan perintah Explorer & keluar segera.
    // Khusus saat eskalasi Mode Admin (--relaunch-admin), tunggu sebentar hingga instance standar selesai menutup.
    let _instance_guard = if is_admin_relaunch {
        let mut acquired = None;
        for _ in 0..40 {
            if let Some(g) = try_acquire_single_instance() {
                acquired = Some(g);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        acquired
    } else {
        match try_acquire_single_instance() {
            Some(guard) => Some(guard),
            None => {
                let _ = send_command_to_pipe(DEFAULT_IPC_PIPE_NAME, &initial_cmd);
                return Ok(());
            }
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RapiDisk — Optimasi Penyimpanan")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([920.0, 600.0])
            .with_icon(Arc::new(build_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "RapiDisk",
        options,
        Box::new(move |cc| Ok(Box::new(RapiDiskApp::new(cc, initial_cmd)))),
    )
}

/// Memuat ikon jendela & taskbar RapiDisk dari aset PNG tersemat (`assets/rapidisk.png`),
/// dengan fallback prosedural ringan jika dekode gagal.
fn build_app_icon() -> egui::IconData {
    if let Ok(img) = image::load_from_memory(APP_ICON_PNG) {
        let rgba_img = img.into_rgba8();
        let (width, height) = rgba_img.dimensions();
        return egui::IconData {
            rgba: rgba_img.into_raw(),
            width,
            height,
        };
    }

    // Fallback prosedural 32x32 RGBA
    let size: u32 = 32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let ax = dx.abs();
            let ay = dy.abs();
            let r_box = 14.5_f32;
            let corner = 5.0_f32;
            let qx = (ax - (r_box - corner)).max(0.0);
            let qy = (ay - (r_box - corner)).max(0.0);
            let sdf_box = (qx * qx + qy * qy).sqrt() - corner;

            let idx = ((y * size + x) * 4) as usize;
            if sdf_box <= 0.5 {
                let bg_alpha = (0.5 - sdf_box).clamp(0.0, 1.0);
                let mut r = 16.0_f32;
                let mut g = 38.0_f32;
                let mut b = 51.0_f32;

                let ring_d = (dist - 8.5).abs();
                if ring_d < 1.9 {
                    let t = (1.9 - ring_d).clamp(0.0, 1.0);
                    r += (34.0_f32 - r) * t;
                    g += (211.0_f32 - g) * t;
                    b += (238.0_f32 - b) * t;
                }

                if dist < 3.0 {
                    let t = (3.0 - dist).clamp(0.0, 1.0);
                    r += (34.0_f32 - r) * t;
                    g += (211.0_f32 - g) * t;
                    b += (238.0_f32 - b) * t;
                }

                rgba[idx] = r as u8;
                rgba[idx + 1] = g as u8;
                rgba[idx + 2] = b as u8;
                rgba[idx + 3] = (bg_alpha * 255.0) as u8;
            }
        }
    }

    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}
