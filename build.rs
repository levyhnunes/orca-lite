fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // GPUI uses resource 1 as the window's icon.
    #[cfg(windows)]
    {
        println!("cargo::rerun-if-changed=assets/app-icon/icon.ico");
        embed_resource::compile("packaging/windows.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("app icon");
    }
}
