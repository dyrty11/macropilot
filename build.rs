// Вшивает значок в .exe. Если не получилось, сборка всё равно идёт, просто без значка.
#[cfg(windows)]
fn main() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    if let Err(e) = res.compile() {
        println!("cargo:warning=значок не вшит: {e}");
    }
}

#[cfg(not(windows))]
fn main() {}
