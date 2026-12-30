fn main() {
    println!("cargo:rerun-if-changed=assets/tapline.rc");
    println!("cargo:rerun-if-changed=assets/tapline.ico");
    println!("cargo:rerun-if-changed=assets/tapline.exe.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/tapline.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("compile tapline Windows resources");
    }
}
