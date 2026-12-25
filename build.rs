use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/rapidisk.rc");
    println!("cargo:rerun-if-changed=assets/rapidisk.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = PathBuf::from("assets/rapidisk.rc");
    if !rc_path.exists() {
        return;
    }

    if target_env == "gnu" {
        let obj_path = out_dir.join("rapidisk_res.o");
        let status = Command::new("windres")
            .args([
                "-I",
                "assets",
                "-i",
                "assets/rapidisk.rc",
                "-O",
                "coff",
                "-o",
                obj_path.to_str().unwrap(),
            ])
            .status();

        match status {
            Ok(st) if st.success() => {
                println!("cargo:rustc-link-arg={}", obj_path.display());
            }
            Ok(st) => {
                println!("cargo:warning=windres gagal dengan status {st}; ikon/versioninfo tidak disematkan.");
            }
            Err(err) => {
                println!("cargo:warning=windres tidak ditemukan ({err}); lewati penyematan ikon Windows.");
            }
        }
    }
}
