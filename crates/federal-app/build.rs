fn main() {
    slint_build::compile("ui/main.slint").expect("Slint compilation failed");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winres::WindowsResource::new();
        res.set_manifest_file("federal.manifest");
        if std::env::var("HOST").as_deref() != std::env::var("TARGET").as_deref() {
            res.set_windres_path("x86_64-w64-mingw32-windres");
        }
        res.compile().expect("Failed to compile Windows resources");
    }
}
