fn main() {
    #[cfg(target_os = "macos")]
    {
        use std::env;
        use std::path::PathBuf;
        use std::process::Command;

        println!("cargo:rerun-if-changed=native/peer_auth.c");

        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        let obj_path = out_dir.join("peer_auth.o");
        let lib_path = out_dir.join("libpeer_auth.a");

        let mut cmd = Command::new("clang");
        cmd.args([
            "-c",
            "-fPIC",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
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
        cmd.args(["native/peer_auth.c", "-o"]).arg(&obj_path);
        let status = cmd.status().expect("compile peer_auth.c");
        assert!(status.success(), "clang failed compiling peer_auth.c");

        let ar_status = Command::new("ar")
            .arg("rcs")
            .arg(&lib_path)
            .arg(&obj_path)
            .status()
            .expect("archive libpeer_auth.a");
        assert!(ar_status.success(), "ar failed creating libpeer_auth.a");

        println!("cargo:rustc-link-search=native={}", out_dir.display());
        println!("cargo:rustc-link-lib=static=peer_auth");
        println!("cargo:rustc-link-lib=bsm");
        println!("cargo:rustc-link-lib=framework=Security");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
    }
}
