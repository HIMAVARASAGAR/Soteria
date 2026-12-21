fn main() {
    #[cfg(target_os = "macos")]
    {
        use std::env;
        use std::path::PathBuf;
        use std::process::Command;

        println!("cargo:rerun-if-changed=native/macos_bridge.m");
        println!("cargo:rerun-if-changed=native/window_controls.inc");

        println!("cargo:rerun-if-changed=native/browser_window.inc");
        println!("cargo:rustc-link-lib=framework=WebKit");
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        let obj_path = out_dir.join("macos_bridge.o");
        let lib_path = out_dir.join("libmacos_bridge.a");

        let mut cmd = Command::new("clang");
        cmd.args([
            "-c",
            "-fobjc-arc",
            "-fPIC",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-Wno-deprecated-declarations",
        ]);
        if let Ok(target) = env::var("TARGET") {
            let clang_target = if target.contains("aarch64") {
                "arm64-apple-darwin"
            } else if target.contains("x86_64") {
                "x86_64-apple-darwin"
            } else {
                ""
            };
            if !clang_target.is_empty() {
                cmd.args(["-target", clang_target]);
            }
        }
        cmd.args(["native/macos_bridge.m", "-o"]).arg(&obj_path);

        let status = cmd.status().expect("invoke Apple clang on macos_bridge.m");
        assert!(status.success(), "clang failed compiling macos_bridge.m");

        let ar_status = Command::new("ar")
            .arg("rcs")
            .arg(&lib_path)
            .arg(&obj_path)
            .status()
            .expect("invoke ar on macos_bridge.o");
        assert!(ar_status.success(), "ar failed creating libmacos_bridge.a");

        println!("cargo:rustc-link-search=native={}", out_dir.display());
        println!("cargo:rustc-link-lib=static=macos_bridge");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
        println!("cargo:rustc-link-lib=framework=ScreenCaptureKit");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
