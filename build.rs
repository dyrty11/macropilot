// Вшивает значок и манифест в .exe. Если не получилось, сборка всё равно идёт, просто без них.
#[cfg(windows)]
fn main() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    // Окно и консоль понимают масштаб экрана, поэтому координаты мыши не съезжают при 125% и выше.
    res.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
</assembly>"#,
    );
    if let Err(e) = res.compile() {
        println!("cargo:warning=значок и манифест не вшиты: {e}");
    }
}

#[cfg(not(windows))]
fn main() {}
