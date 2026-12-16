fn main() {
    #[cfg(target_os = "linux")]
    build_linux_web_extension();

    tauri_build::build()
}

#[cfg(target_os = "linux")]
fn build_linux_web_extension() {
    use std::{env, path::PathBuf, process::Command};

    println!("cargo:rerun-if-changed=src/web_extension.c");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let out_so = out_dir.join("libyoublock_ext.so");

    let pkg_output = ["webkit2gtk-web-extension-4.1", "webkit2gtk-web-extension-4.0"]
        .into_iter()
        .find_map(|pkg| {
            let out = Command::new("pkg-config")
                .args(["--cflags", "--libs", pkg])
                .output()
                .ok()?;
            out.status.success().then_some(out)
        })
        .expect("pkg-config could not find webkit2gtk-web-extension-4.1 or 4.0");

    let pkg_flags = String::from_utf8(pkg_output.stdout).expect("non-UTF-8 pkg-config output");
    let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());

    let mut cmd = Command::new(&cc);
    cmd.args(["-shared", "-fPIC", "-O2", "src/web_extension.c", "-o"])
        .arg(&out_so)
        .args(pkg_flags.split_whitespace())
        .arg("-ldl");

    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to invoke {cc}: {e}"));
    assert!(status.success(), "failed to compile src/web_extension.c");
}
