//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/bar.ico")
        .set_manifest_file("res/bar.manifest")
        .set("ProductName", "Bar")
        .set("FileDescription", "Bar")
        .set("CompanyName", "Bang Studio")
        .set("OriginalFilename", "bar.exe")
        .set("InternalName", "bar")
        .set("LegalCopyright", "Bang Studio, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
