use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/minepro.ico");
    println!("cargo:rerun-if-changed=assets/minepro.rc");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
        let res_obj = out_dir.join("minepro_res.o");
        let status = Command::new("windres")
            .args(["assets/minepro.rc", "-O", "coff", "-o"])
            .arg(&res_obj)
            .status();
        if let Ok(s) = status {
            if s.success() {
                println!("cargo:rustc-link-arg={}", res_obj.display());
            }
        }
    }
}
