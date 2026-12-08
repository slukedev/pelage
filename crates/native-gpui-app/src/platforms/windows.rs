//! Windows: `app.ico`, the application manifest, a resource script and its compiled `.res`, and
//! an MSIX package manifest with its assets.

use uuid::Uuid;

use crate::error::{Error, Result};
use crate::escape::{rc, xml};
use crate::generate::Icons;
use crate::ico;
use crate::image::Rgba;
use crate::manifest::Manifest;
use crate::output::Output;
use crate::platforms::hex;
use crate::res::{ResWriter, VersionInfo};

pub(crate) fn generate(manifest: &Manifest, icons: &mut Icons, out: &mut Output) -> Result<()> {
    let images: Vec<(u32, Vec<u8>)> = ico::SIZES
        .iter()
        .map(|&size| (size, icons.source.square(size).to_png()))
        .collect();
    out.write("windows/app.ico", &ico::write(&images))?;

    let app_manifest = app_manifest();
    out.write("windows/app.manifest", app_manifest.as_bytes())?;
    out.write("windows/app.rc", resource_script(manifest).as_bytes())?;

    let version = version_info(manifest);
    let mut with_manifest = ResWriter::new();
    with_manifest
        .icon_group(&images)
        .version(&version)
        .manifest(&app_manifest);
    out.write("windows/app.res", &with_manifest.finish())?;
    let mut without_manifest = ResWriter::new();
    without_manifest.icon_group(&images).version(&version);
    out.write("windows/app-no-manifest.res", &without_manifest.finish())?;

    out.write(
        "windows/msix/AppxManifest.xml",
        appx_manifest(manifest)?.as_bytes(),
    )?;
    for (name, image) in msix_assets(icons) {
        out.write(&format!("windows/msix/Assets/{name}"), &image.to_png())?;
    }
    Ok(())
}

/// `FILEVERSION`: the version's three numbers and 0.
fn four_part(manifest: &Manifest) -> [u16; 4] {
    let [a, b, c] = manifest.app.version.core;
    [a, b, c, 0]
}

fn version_info(manifest: &Manifest) -> VersionInfo {
    let [a, b, c, d] = four_part(manifest);
    let dotted = format!("{a}.{b}.{c}.{d}");
    VersionInfo {
        version: four_part(manifest),
        strings: string_table(manifest, &dotted)
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect(),
    }
}

/// The `StringFileInfo` keys, in the order rc.exe users write them.
fn string_table(manifest: &Manifest, dotted: &str) -> Vec<(&'static str, Option<String>)> {
    let app = &manifest.app;
    vec![
        ("CompanyName", app.publisher.clone()),
        ("FileDescription", Some(app.name.clone())),
        ("FileVersion", Some(dotted.to_string())),
        ("InternalName", Some(app.executable.clone())),
        ("LegalCopyright", app.copyright.clone()),
        ("OriginalFilename", Some(format!("{}.exe", app.executable))),
        ("ProductName", Some(app.name.clone())),
        ("ProductVersion", Some(app.version.text.clone())),
    ]
}

/// The application manifest: run as invoker, Windows 10 and 11, per-monitor v2 DPI awareness,
/// long paths, UTF-8 as the active code page and Common Controls 6.
pub(crate) fn app_manifest() -> String {
    String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
        "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\">\n",
        "  <trustInfo xmlns=\"urn:schemas-microsoft-com:asm.v3\">\n",
        "    <security>\n",
        "      <requestedPrivileges>\n",
        "        <requestedExecutionLevel level=\"asInvoker\" uiAccess=\"false\" />\n",
        "      </requestedPrivileges>\n",
        "    </security>\n",
        "  </trustInfo>\n",
        "  <compatibility xmlns=\"urn:schemas-microsoft-com:compatibility.v1\">\n",
        "    <application>\n",
        "      <!-- Windows 10 and 11 -->\n",
        "      <supportedOS Id=\"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}\" />\n",
        "      <maxversiontested Id=\"10.0.26100.0\" />\n",
        "    </application>\n",
        "  </compatibility>\n",
        "  <application xmlns=\"urn:schemas-microsoft-com:asm.v3\">\n",
        "    <windowsSettings>\n",
        "      <dpiAware xmlns=\"http://schemas.microsoft.com/SMI/2005/WindowsSettings\">true/pm</dpiAware>\n",
        "      <dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2</dpiAwareness>\n",
        "      <longPathAware xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">true</longPathAware>\n",
        "      <activeCodePage xmlns=\"http://schemas.microsoft.com/SMI/2019/WindowsSettings\">UTF-8</activeCodePage>\n",
        "    </windowsSettings>\n",
        "  </application>\n",
        "  <dependency>\n",
        "    <dependentAssembly>\n",
        "      <assemblyIdentity type=\"win32\" name=\"Microsoft.Windows.Common-Controls\" version=\"6.0.0.0\"\n",
        "        processorArchitecture=\"*\" publicKeyToken=\"6595b64144ccf1df\" language=\"*\" />\n",
        "    </dependentAssembly>\n",
        "  </dependency>\n",
        "</assembly>\n",
    ))
}

/// The resource script equivalent of `app.res`, for rc.exe, llvm-rc or windres.
pub(crate) fn resource_script(manifest: &Manifest) -> String {
    let [a, b, c, d] = four_part(manifest);
    let dotted = format!("{a}.{b}.{c}.{d}");
    let mut values = String::new();
    for (key, value) in string_table(manifest, &dotted) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            values.push_str(&format!(
                "            VALUE \"{key}\", \"{}\"\n",
                rc(&value)
            ));
        }
    }
    format!(
        "// Generated by native-gpui-app from NativeApp.toml. Do not edit.\n\
         #pragma code_page(65001)\n\
         \n\
         1 ICON \"app.ico\"\n\
         \n\
         // NativeGPUI's gpui dependency embeds its own manifest; drop this line when linking with it.\n\
         1 24 \"app.manifest\"\n\
         \n\
         1 VERSIONINFO\n\
         FILEVERSION {a},{b},{c},{d}\n\
         PRODUCTVERSION {a},{b},{c},{d}\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n    \
             BLOCK \"StringFileInfo\"\n    \
             BEGIN\n        \
                 BLOCK \"040904B0\"\n        \
                 BEGIN\n\
         {values}        \
                 END\n    \
             END\n    \
             BLOCK \"VarFileInfo\"\n    \
             BEGIN\n        \
                 VALUE \"Translation\", 0x409, 1200\n    \
             END\n\
         END\n"
    )
}

/// The Windows App Runtime framework package NativeGPUI's WinUI controls use.
const RUNTIME_PACKAGE: &str = "Microsoft.WindowsAppRuntime.2";
const MICROSOFT_PUBLISHER: &str =
    "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";

/// Characters that would need escaping in a distinguished name.
const DN_SPECIAL: &[char] = &[',', '+', '"', '\\', '<', '>', ';', '=', '#'];

/// The `TaskId` of the package's startup task: the id's parts in title case, letters and
/// digits only, then `Startup`, so it starts with a letter whatever the id holds.
/// `com.example.field-notes` gives `ComExampleFieldNotesStartup`.
fn startup_task_id(id: &str) -> String {
    let mut task = String::new();
    for part in id.split(['.', '-']) {
        let mut chars = part.chars().filter(char::is_ascii_alphanumeric);
        if let Some(first) = chars.next() {
            task.push(first.to_ascii_uppercase());
            task.extend(chars);
        }
    }
    if !task.starts_with(|c: char| c.is_ascii_alphabetic()) {
        task.insert_str(0, "App");
    }
    task.push_str("Startup");
    task
}

/// The namespace of every toast activator CLSID this crate derives. Fixed: changing it changes
/// every app's CLSID.
const TOAST_ACTIVATOR_NAMESPACE: Uuid = Uuid::from_u128(0x4e88_4883_5ac1_4fb6_b1e0_596e_2b99_4124);

/// The `ToastActivatorCLSID` and COM class of the package: a name-based (v5, SHA-1) UUID of the
/// app id, so it is the same on every run and differs between apps.
fn toast_activator_clsid(id: &str) -> String {
    Uuid::new_v5(&TOAST_ACTIVATOR_NAMESPACE, id.as_bytes())
        .hyphenated()
        .encode_upper(&mut Uuid::encode_buffer())
        .to_owned()
}

pub(crate) fn appx_manifest(manifest: &Manifest) -> Result<String> {
    let app = &manifest.app;
    if !(3..=50).contains(&app.id.len()) {
        return Err(Error::invalid(
            "[app] id (for MSIX)",
            format!(
                "is {} bytes; an MSIX identity name is 3 to 50",
                app.id.len()
            ),
        ));
    }
    let publisher_dn = match (&manifest.platforms.msix_publisher, &app.publisher) {
        (Some(dn), _) => dn.clone(),
        (None, Some(publisher)) if !publisher.contains(DN_SPECIAL) => format!("CN={publisher}"),
        (None, Some(_)) => {
            return Err(Error::invalid(
                "[platforms.windows] msix_publisher",
                "is needed: [app] publisher has characters a distinguished name must escape; set msix_publisher to your signing certificate's subject",
            ));
        }
        (None, None) => format!("CN={}", app.name.replace(DN_SPECIAL, " ")),
    };
    let publisher_name = app.publisher.as_deref().unwrap_or(&app.name);
    let description = app.description.as_deref().unwrap_or(&app.name);
    let [a, b, c, d] = four_part(manifest);
    let background = manifest
        .icon
        .background
        .map_or_else(|| "transparent".to_string(), hex);

    let mut extensions = String::new();
    for scheme in &manifest.url_schemes {
        extensions.push_str(&format!(
            "        <uap:Extension Category=\"windows.protocol\">\n          <uap:Protocol Name=\"{}\" />\n        </uap:Extension>\n",
            xml(scheme)
        ));
    }
    for document in &manifest.documents {
        let mut types = String::new();
        for extension in &document.extensions {
            types.push_str(&format!(
                "              <uap:FileType ContentType=\"{}\">.{}</uap:FileType>\n",
                xml(&document.mime),
                xml(extension)
            ));
        }
        extensions.push_str(&format!(
            "        <uap:Extension Category=\"windows.fileTypeAssociation\">\n          <uap:FileTypeAssociation Name=\"{}\">\n            <uap:DisplayName>{}</uap:DisplayName>\n            <uap:SupportedFileTypes>\n{types}            </uap:SupportedFileTypes>\n          </uap:FileTypeAssociation>\n        </uap:Extension>\n",
            xml(&document.slug),
            xml(&document.name)
        ));
    }
    extensions.push_str(&format!(
        "        <uap5:Extension Category=\"windows.startupTask\" Executable=\"{}.exe\" EntryPoint=\"Windows.FullTrustApplication\">\n          <uap5:StartupTask TaskId=\"{}\" Enabled=\"false\" DisplayName=\"{}\" />\n        </uap5:Extension>\n",
        xml(&app.executable),
        startup_task_id(&app.id),
        xml(&app.name)
    ));
    // The Windows App SDK starts the app through this COM class when a notification is clicked
    // after the app quit.
    let clsid = toast_activator_clsid(&app.id);
    extensions.push_str(&format!(
        "        <desktop:Extension Category=\"windows.toastNotificationActivation\">\n          <desktop:ToastNotificationActivation ToastActivatorCLSID=\"{clsid}\" />\n        </desktop:Extension>\n        <com:Extension Category=\"windows.comServer\">\n          <com:ComServer>\n            <com:ExeServer Executable=\"{}.exe\" DisplayName=\"{}\" Arguments=\"----AppNotificationActivated:\">\n              <com:Class Id=\"{clsid}\" />\n            </com:ExeServer>\n          </com:ComServer>\n        </com:Extension>\n",
        xml(&app.executable),
        xml(&app.name)
    ));
    let extensions = format!("      <Extensions>\n{extensions}      </Extensions>\n");

    let permissions = &manifest.permissions;
    let mut capabilities = String::new();
    if permissions.local_network.is_some() {
        capabilities.push_str("    <Capability Name=\"privateNetworkClientServer\" />\n");
    }
    for (granted, name) in [
        (permissions.photos.is_some(), "picturesLibrary"),
        (permissions.contacts.is_some(), "contacts"),
        (permissions.calendars.is_some(), "appointments"),
    ] {
        if granted {
            capabilities.push_str(&format!("    <uap:Capability Name=\"{name}\" />\n"));
        }
    }
    capabilities.push_str("    <rescap:Capability Name=\"runFullTrust\" />\n");
    for (granted, name) in [
        (permissions.bluetooth.is_some(), "bluetooth"),
        (permissions.location.is_some(), "location"),
        (permissions.microphone.is_some(), "microphone"),
        (permissions.camera.is_some(), "webcam"),
    ] {
        if granted {
            capabilities.push_str(&format!("    <DeviceCapability Name=\"{name}\" />\n"));
        }
    }

    Ok(format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by native-gpui-app from NativeApp.toml. Do not edit. -->
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:uap5="http://schemas.microsoft.com/appx/manifest/uap/windows10/5"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  xmlns:com="http://schemas.microsoft.com/appx/manifest/com/windows10"
  xmlns:desktop="http://schemas.microsoft.com/appx/manifest/desktop/windows10"
  IgnorableNamespaces="uap uap5 rescap com desktop">
  <Identity Name="{id}" Publisher="{publisher_dn}" Version="{a}.{b}.{c}.{d}" ProcessorArchitecture="neutral" />
  <Properties>
    <DisplayName>{name}</DisplayName>
    <PublisherDisplayName>{publisher_name}</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />
    <PackageDependency Name="{runtime}" MinVersion="0.0.0.0" Publisher="{microsoft}" />
  </Dependencies>
  <Resources>
    <Resource Language="en-us" />
  </Resources>
  <Applications>
    <Application Id="App" Executable="{executable}.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements
        DisplayName="{name}"
        Description="{description}"
        BackgroundColor="{background}"
        Square150x150Logo="Assets\Square150x150Logo.png"
        Square44x44Logo="Assets\Square44x44Logo.png">
        <uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png" />
        <uap:SplashScreen Image="Assets\SplashScreen.png" />
      </uap:VisualElements>
{extensions}    </Application>
  </Applications>
  <Capabilities>
{capabilities}  </Capabilities>
</Package>
"#,
        id = xml(&app.id),
        publisher_dn = xml(&publisher_dn),
        name = xml(&app.name),
        publisher_name = xml(publisher_name),
        runtime = RUNTIME_PACKAGE,
        microsoft = xml(MICROSOFT_PUBLISHER),
        executable = xml(&app.executable),
        description = xml(description),
    ))
}

/// The MSIX image set: plated and unplated taskbar sizes, tiles, store logo and splash screen
/// at scale 100 and 200.
fn msix_assets(icons: &mut Icons) -> Vec<(String, Rgba)> {
    let mut assets = Vec::new();
    for (scale, factor) in [(100, 1), (200, 2)] {
        assets.push((
            format!("Square44x44Logo.scale-{scale}.png"),
            icons.source.square(44 * factor),
        ));
        assets.push((
            format!("StoreLogo.scale-{scale}.png"),
            icons.source.square(50 * factor),
        ));
        // Tiles show the icon at two thirds of the tile's height, centred.
        for (name, width, height) in [
            ("Square150x150Logo", 150, 150),
            ("Wide310x150Logo", 310, 150),
            ("SplashScreen", 620, 300),
        ] {
            let (width, height) = (width * factor, height * factor);
            let size = height * 2 / 3;
            let icon = icons.source.square(size);
            assets.push((
                format!("{name}.scale-{scale}.png"),
                icon.place_on(width, height, (width - size) / 2, (height - size) / 2, None),
            ));
        }
    }
    for size in [16, 24, 32, 48, 256] {
        let icon = icons.source.square(size);
        assets.push((
            format!("Square44x44Logo.targetsize-{size}.png"),
            icon.clone(),
        ));
        assets.push((
            format!("Square44x44Logo.targetsize-{size}_altform-unplated.png"),
            icon,
        ));
    }
    assets.sort_by(|a, b| a.0.cmp(&b.0));
    assets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_task_id_is_letters_and_digits_from_the_app_id() {
        assert_eq!(
            startup_task_id("com.example.field-notes"),
            "ComExampleFieldNotesStartup"
        );
        assert_eq!(startup_task_id("2048.game"), "App2048GameStartup");
    }

    #[test]
    fn the_toast_activator_clsid_is_stable_per_app_id() {
        let clsid = toast_activator_clsid("com.example.field-notes");
        assert_eq!(clsid, toast_activator_clsid("com.example.field-notes"));
        assert_ne!(clsid, toast_activator_clsid("com.example.other"));
        let parsed = Uuid::parse_str(&clsid).expect("a GUID");
        assert_eq!(parsed.get_version_num(), 5);
        assert_eq!(clsid, clsid.to_uppercase());
        assert_eq!(clsid.len(), 36);
    }
}
