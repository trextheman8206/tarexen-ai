fn main() {
    println!("cargo:rerun-if-changed=tarexen.ico");
    println!("cargo:rerun-if-changed=../dist/free/TAREXEN.html");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("tarexen.ico");
        res.set("ProductName", "TAREXEN");
        res.set("FileDescription", "TAREXEN - AI chat, agents and coding");
        res.set("LegalCopyright", "Apache-2.0");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {}", e);
        }
    }
}
