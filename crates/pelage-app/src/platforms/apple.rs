//! Info.plist keys macOS and iOS share.

use crate::manifest::{DocumentRole, Manifest};
use crate::plist::{Dict, set};

/// The bundle's marketing version: three numbers, as `CFBundleShortVersionString` requires.
pub(crate) fn short_version(manifest: &Manifest) -> String {
    let [a, b, c] = manifest.app.version.core;
    format!("{a}.{b}.{c}")
}

/// The entitlements an app link needs, `com.apple.developer.associated-domains` with an
/// `applinks:` entry per host, or `None` when the manifest claims no links. Sign the bundle
/// with it; the app's provisioning profile must allow Associated Domains.
pub(crate) fn entitlements(manifest: &Manifest) -> Option<String> {
    let mut domains: Vec<String> = Vec::new();
    for link in &manifest.app_links {
        let domain = format!("applinks:{}", link.host);
        if !domains.contains(&domain) {
            domains.push(domain);
        }
    }
    if domains.is_empty() {
        return None;
    }
    let mut dict = Dict::new();
    set(&mut dict, "com.apple.developer.associated-domains", domains);
    Some(crate::plist::to_xml(&dict))
}

/// Identity, versions, URL types, document types and usage descriptions.
pub(crate) fn common(manifest: &Manifest, ios: bool) -> Dict {
    let app = &manifest.app;
    let mut dict = Dict::new();
    set(&mut dict, "CFBundleDevelopmentRegion", "en");
    set(&mut dict, "CFBundleDisplayName", app.name.as_str());
    set(&mut dict, "CFBundleExecutable", app.executable.as_str());
    set(&mut dict, "CFBundleIdentifier", app.id.as_str());
    set(&mut dict, "CFBundleInfoDictionaryVersion", "6.0");
    set(&mut dict, "CFBundleName", app.name.as_str());
    set(&mut dict, "CFBundlePackageType", "APPL");
    set(
        &mut dict,
        "CFBundleShortVersionString",
        short_version(manifest),
    );
    set(&mut dict, "CFBundleVersion", app.build.to_string());

    if !manifest.url_schemes.is_empty() {
        let mut url_type = Dict::new();
        set(&mut url_type, "CFBundleTypeRole", "Editor");
        set(&mut url_type, "CFBundleURLName", app.id.as_str());
        set(
            &mut url_type,
            "CFBundleURLSchemes",
            manifest.url_schemes.clone(),
        );
        set(&mut dict, "CFBundleURLTypes", vec![url_type]);
    }

    if !manifest.documents.is_empty() {
        let mut types = Vec::new();
        let mut exported = Vec::new();
        for document in &manifest.documents {
            let (uti, rank) = match &document.uti {
                Some(uti) => (uti.clone(), "Alternate"),
                None => (format!("{}.{}", app.id, document.slug), "Owner"),
            };
            let mut entry = Dict::new();
            set(&mut entry, "CFBundleTypeName", document.name.as_str());
            let role = match document.role {
                DocumentRole::Viewer => "Viewer",
                DocumentRole::Editor => "Editor",
            };
            set(&mut entry, "CFBundleTypeRole", role);
            set(&mut entry, "LSHandlerRank", rank);
            set(&mut entry, "LSItemContentTypes", vec![uti.clone()]);
            types.push(entry);

            if document.uti.is_none() {
                let mut tags = Dict::new();
                set(
                    &mut tags,
                    "public.filename-extension",
                    document.extensions.clone(),
                );
                set(&mut tags, "public.mime-type", vec![document.mime.clone()]);
                let mut declaration = Dict::new();
                set(
                    &mut declaration,
                    "UTTypeConformsTo",
                    vec!["public.data", "public.content"],
                );
                set(
                    &mut declaration,
                    "UTTypeDescription",
                    document.name.as_str(),
                );
                set(&mut declaration, "UTTypeIdentifier", uti);
                set(&mut declaration, "UTTypeTagSpecification", tags);
                exported.push(declaration);
            }
        }
        set(&mut dict, "CFBundleDocumentTypes", types);
        if !exported.is_empty() {
            set(&mut dict, "UTExportedTypeDeclarations", exported);
        }
        if ios {
            // Opened documents arrive as copies in the app's Inbox; editing in place needs a
            // file coordinator the app does not have.
            set(&mut dict, "LSSupportsOpeningDocumentsInPlace", false);
        }
    }

    let permissions = &manifest.permissions;
    let usage: [(&str, Option<&String>); 8] = [
        ("NSCameraUsageDescription", permissions.camera.as_ref()),
        (
            "NSMicrophoneUsageDescription",
            permissions.microphone.as_ref(),
        ),
        (
            "NSPhotoLibraryUsageDescription",
            permissions.photos.as_ref(),
        ),
        (
            "NSLocationWhenInUseUsageDescription",
            permissions.location.as_ref(),
        ),
        ("NSContactsUsageDescription", permissions.contacts.as_ref()),
        (
            "NSCalendarsFullAccessUsageDescription",
            permissions.calendars.as_ref(),
        ),
        (
            "NSBluetoothAlwaysUsageDescription",
            permissions.bluetooth.as_ref(),
        ),
        (
            "NSLocalNetworkUsageDescription",
            permissions.local_network.as_ref(),
        ),
    ];
    for (key, text) in usage {
        if let Some(text) = text {
            set(&mut dict, key, text.as_str());
        }
    }
    if ios && let Some(text) = &permissions.photos {
        set(
            &mut dict,
            "NSPhotoLibraryAddUsageDescription",
            text.as_str(),
        );
    }
    dict
}
