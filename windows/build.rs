use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/gnevify.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let resource = out.join("gnevify.res");
    let script = out.join("gnevify.rc");
    let icon = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("assets/gnevify.ico");
    std::fs::write(&script, format!("1 ICON \"{}\"\n", icon.display().to_string().replace('\\', "\\\\"))).unwrap();
    let rc = env::var_os("RC").map(PathBuf::from).or_else(|| {
        let root = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
        std::fs::read_dir(root).ok()?.flatten().map(|e| e.path().join("x64/rc.exe"))
            .filter(|p| p.is_file()).max()
    }).unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(rc).arg("/nologo").arg("/fo").arg(&resource).arg(&script).status()
        .expect("Windows SDK resource compiler is required to embed the Gnevify icon");
    assert!(status.success(), "Could not compile the Gnevify Windows icon");
    println!("cargo:rustc-link-arg-bin=gnevify={}", resource.display());
}
