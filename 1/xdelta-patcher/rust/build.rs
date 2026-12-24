//! Na Windows osadza ikonę (`lite/icon.ico`) i informacje o wersji w plikach .exe (jak `/win32icon` w wersji C#).
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=../lite/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let _ = embed_resource::compile("app.rc", embed_resource::NONE);
    }
}
