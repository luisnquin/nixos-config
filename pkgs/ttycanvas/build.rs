use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/blackwall.zig");
    println!("cargo:rerun-if-env-changed=TTY_SCENES_SRC");
    println!("cargo:rerun-if-env-changed=ZIG");
    let scenes =
        env::var("TTY_SCENES_SRC").expect("TTY_SCENES_SRC must point at a tty-scenes checkout");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new(env::var_os("ZIG").unwrap_or("zig".into()))
        .args([
            "build-lib",
            "-static",
            "-fPIC",
            "-fcompiler-rt",
            "-OReleaseSafe",
            "-mcpu=baseline",
        ])
        .args(["--dep", "tty_scenes", "-Mroot=src/blackwall.zig"])
        .arg(format!("-Mtty_scenes={scenes}/src/root.zig"))
        .arg(format!(
            "-femit-bin={}",
            out.join("libblackwall.a").display()
        ))
        .arg("--cache-dir")
        .arg(out.join("zig-cache"))
        .arg("--global-cache-dir")
        .arg(out.join("zig-cache"))
        .status()
        .expect("cannot run zig");
    assert!(status.success(), "zig build-lib failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=blackwall");
}
