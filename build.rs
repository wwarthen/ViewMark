fn main() {
    // Application icon and version information (resources.rc), compiled with the Windows
    // SDK resource compiler that comes with the Visual Studio C++ build tools.
    println!("cargo:rerun-if-changed=resources.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    embed_resource::compile("resources.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
