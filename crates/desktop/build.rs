#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=../../build/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    const MANIFEST_TEMPLATE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity
    version="{ASSEMBLY_VERSION}"
    processorArchitecture="*"
    name="com.thuantran.github-contribution-filler"
    type="win32"
  />
  <description>GitHub Contribution Graph Visualizer &amp; Safe Commit Backfiller</description>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
</assembly>
"#;

    let version = env!("CARGO_PKG_VERSION");
    let assembly_version = format!(
        "{}.{}.{}.0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let manifest = MANIFEST_TEMPLATE.replace("{ASSEMBLY_VERSION}", &assembly_version);

    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../build/icon.ico")
        .set("ProductName", "GitHub Contribution Filler")
        .set(
            "FileDescription",
            "GitHub Contribution Graph Visualizer & Safe Commit Backfiller",
        )
        .set("FileVersion", version)
        .set("ProductVersion", version)
        .set_manifest(&manifest);

    if let Err(err) = res.compile() {
        panic!("failed to compile Windows resource: {err}");
    }
}

#[cfg(not(windows))]
fn main() {}
