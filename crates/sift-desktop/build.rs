//! The icon and version of the Windows executable.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = "../../packaging/windows/proton-sift.ico";
    println!("cargo::rerun-if-changed={icon}");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(icon)
        .set("ProductName", "Proton Sift")
        .set("FileDescription", "Proton Sift")
        .set("CompanyName", "narl.io");
    if let Err(error) = resource.compile() {
        // A missing resource compiler costs the icon, not the build.
        println!("cargo::warning=no Windows resources embedded: {error}");
    }
}
