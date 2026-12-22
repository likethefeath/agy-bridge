fn main() {
    println!("cargo:rerun-if-changed=ag-bridge.manifest");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("ag-bridge.manifest");
        res.set("ProductName", "AGY Bridge");
        res.set("FileDescription", "AGY Bridge Desktop");
        res.set("LegalCopyright", "MIT");
        if std::path::Path::new("assets/icon.ico").exists() {
            res.set_icon("assets/icon.ico");
        }
        res.compile().expect("Failed to compile Windows resources");
    }
}
