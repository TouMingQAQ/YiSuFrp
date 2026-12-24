fn main() {
    println!("cargo:rerun-if-changed=assets/yisu.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/yisu.ico")
            .compile()
            .expect("compile YiSuFrp icon");
    }
}
