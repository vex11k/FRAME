fn main() {
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("icon.ico");
    resource.set("ProductName", "FRAME");
    resource.set("FileDescription", "FRAME performance overlay");
    resource.compile().expect("could not add the icon");

    // Release builds only, so plain `cargo run` still works.
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    }
}