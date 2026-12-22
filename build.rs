fn main() {
    println!("cargo:rerun-if-changed=branding/ico");
    let level = if std::env::var_os("CARGO_FEATURE_DEV").is_some() { "asInvoker" } else { "requireAdministrator" };
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id("branding/ico/pm-installer-app.ico", "1");
    res.set_icon_with_id("branding/ico/pm-installer-done.ico", "2");
    res.set_icon_with_id("branding/ico/pm-installer-failed.ico", "3");
    res.set("ProductName", "PM Installer");
    res.set("FileDescription", "PM Installer");
    res.set_manifest(&format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="{level}" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
  </windowsSettings></application>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>"#
    ));
    res.compile().expect("embed the icon and manifest");
    // Windows loads the whole exe into memory when it starts from a removable or network
    // drive, so pulling the drive out doesn't crash the app.
    println!("cargo:rustc-link-arg-bins=/SWAPRUN:CD");
    println!("cargo:rustc-link-arg-bins=/SWAPRUN:NET");
}
