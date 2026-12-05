//! On Windows, puts the app's icon and name into theia.exe's resources, so
//! Explorer, shortcuts and the Start menu show the icon and Task Manager shows
//! "Theia". The window sets its own icon at run time (src/app_icon.rs).

fn main() {
    const ICON: &str = "assets/app-icon/theia.ico";
    println!("cargo::rerun-if-changed={ICON}");
    // The build script runs on the host, so ask about the target.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon(ICON)
        .set("FileDescription", "Theia")
        .set("ProductName", "Theia");
    resources
        .compile()
        .expect("failed to embed the Windows resources");
}
