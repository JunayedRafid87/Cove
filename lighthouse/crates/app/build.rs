//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/lighthouse.ico")
        .set_manifest_file("res/lighthouse.manifest")
        .set("ProductName", "Lighthouse")
        .set("FileDescription", "Lighthouse")
        .set("LegalCopyright", "Lighthouse contributors; parts from Islet and Smooth; GPL-3.0");
    if let Err(e) = r.compile() {
        println!("cargo:warning=no icon: {e}");
    }
}
