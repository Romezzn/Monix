//! Gives Monix.exe its icon and the details Windows shows about it.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=monix.ico");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("monix.ico");
    // Task Manager uses the description as the program's name.
    res.set("FileDescription", "Monix");
    res.set("ProductName", "Monix");
    res.set("LegalCopyright", "MIT License");
    res.set("OriginalFilename", "Monix.exe");
    res.compile().expect("the Windows SDK (rc.exe) is needed to embed the icon");
}
