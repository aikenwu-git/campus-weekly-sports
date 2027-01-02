fn main() {
    println!("cargo:rerun-if-changed=../assets/app.ico");
    println!("cargo:rerun-if-changed=../web/index.html");
    println!("cargo:rerun-if-changed=../web/favicon.png");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        if let Ok(tk) = std::env::var("WINRES_TOOLKIT") {
            if !tk.trim().is_empty() {
                res.set_toolkit_path(&tk);
            }
        }
        if std::path::Path::new("../assets/app.ico").exists() {
            res.set_icon("../assets/app.ico");
        }
        res.set("ProductName", "Campus Weekly Sports");
        res.set("FileDescription", "Campus Weekly Sports Broadcast Studio & 1080p60 Renderer");
        res.set("LegalCopyright", "Campus Weekly Sports");
        res.set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>"#,
        );
        if let Err(err) = res.compile() {
            panic!("winresource failed: {err}");
        }
    }
}
