// Выбор приложения и версии при сборке:
//   INSTALLER_APP=macropilot|filepilot|clippilot  (по умолчанию macropilot)
//   INSTALLER_VERSION=0.8.0             (какую версию ставить по умолчанию; без значения берётся последняя)
//   INSTALLER_ICON=путь\к\значку.ico    (по умолчанию значок MacroPilot)
fn main() {
    for v in ["INSTALLER_APP", "INSTALLER_VERSION", "INSTALLER_ICON"] {
        println!("cargo:rerun-if-env-changed={v}");
    }
    let app = std::env::var("INSTALLER_APP").unwrap_or_else(|_| "macropilot".into());
    println!("cargo:rustc-env=PILOT_APP={app}");
    println!("cargo:rustc-env=PILOT_VERSION={}", std::env::var("INSTALLER_VERSION").unwrap_or_default());
    resources(&app);
}

#[cfg(windows)]
fn resources(app: &str) {
    let name = match app {
        "filepilot" => "FilePilot",
        "clippilot" => "ClipPilot",
        _ => "MacroPilot",
    };
    let icon = std::env::var("INSTALLER_ICON").unwrap_or_else(|_| "assets/macropilot.ico".into());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(&icon);
    res.set("ProductName", &format!("{name} Setup"));
    res.set("FileDescription", &format!("Установщик {name}"));
    res.set("CompanyName", "dyrty11");
    res.set("LegalCopyright", "MIT License, dyrty11");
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
fn resources(_app: &str) {}
