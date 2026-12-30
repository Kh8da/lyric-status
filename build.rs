fn main() {
    println!("cargo:rerun-if-changed=assets");
    // Only needed for lookups, so starting up does not wait for them.
    for arg in ["/DELAYLOAD:winhttp.dll", "/DELAYLOAD:crypt32.dll", "/DELAYLOAD:imm32.dll", "delayimp.lib"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
    winresource::WindowsResource::new()
        .set_icon("assets/app.ico")
        .set_manifest_file("assets/app.manifest")
        .set("FileDescription", "Lyric Status")
        .set("ProductName", "Lyric Status")
        .set("CompanyName", "Kh8da")
        .set("LegalCopyright", "MIT License")
        .compile()
        .expect("the icon and manifest should compile");
}
