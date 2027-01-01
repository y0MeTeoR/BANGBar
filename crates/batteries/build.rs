//! Compiles the drivers of BatteryHub (see `native/UPSTREAM.md`) into the program.
fn main() {
    println!("cargo:rerun-if-changed=native");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut files: Vec<_> = std::fs::read_dir("native/drivers").expect("native/drivers").flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "cpp")).collect();
    files.sort();
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .files(files)
        .file("native/hid.cpp")
        .file("native/bridge.cpp")
        .flags(["/permissive-", "/EHsc", "/utf-8", "/Gy", "/Gw"])
        .define("NOMINMAX", None)
        .define("_CRT_SECURE_NO_WARNINGS", None)
        .define("_UNICODE", None)
        .define("UNICODE", None)
        .define("_WIN32_WINNT", "0x0A00")
        .define("WINVER", "0x0A00")
        // They are small and wait for devices most of the time.
        .opt_level_str("s")
        .debug(false)
        .warnings(false)
        .compile("batteries");
    for lib in ["hid", "setupapi", "cfgmgr32", "ole32", "oleaut32", "user32", "shell32", "advapi32", "runtimeobject", "ws2_32", "bluetoothapis"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}
