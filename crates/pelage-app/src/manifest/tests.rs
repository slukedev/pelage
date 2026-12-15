use super::*;

const MINIMAL: &str = r#"
[app]
name = "Notes"
id = "com.example.notes"
version = "1.0.0"

[icon]
source = "icon.png"
"#;

fn parse(text: &str) -> Result<Manifest> {
    Manifest::parse(text, Path::new("NativeApp.toml"), &Defaults::default())
}

fn error(text: &str) -> String {
    parse(text).unwrap_err().to_string()
}

/// The minimal manifest with `extra` appended to the `[app]` table.
fn with_app(extra: &str) -> String {
    MINIMAL.replace(
        "version = \"1.0.0\"",
        &format!("version = \"1.0.0\"\n{extra}"),
    )
}

fn with_icon(extra: &str) -> String {
    MINIMAL.replace(
        "source = \"icon.png\"",
        &format!("source = \"icon.png\"\n{extra}"),
    )
}

#[test]
fn minimal_manifest_parses_with_defaults() {
    let manifest = parse(MINIMAL).unwrap();
    assert_eq!(manifest.app.build, 1);
    assert_eq!(manifest.app.executable, "notes");
    assert_eq!(manifest.platforms.macos_minimum, "26.0");
    assert_eq!(manifest.platforms.ios_minimum, "26.0");
    assert_eq!(manifest.platforms.android_min_sdk, 31);
    assert_eq!(manifest.icon.android_inset, 21);
    assert!(manifest.url_schemes.is_empty() && manifest.documents.is_empty());
}

#[test]
fn unknown_key_is_named_with_its_line() {
    let message = error(&with_app("colour = \"#FFFFFF\""));
    assert!(message.contains("colour"), "{message}");
    assert!(message.contains("line 6"), "{message}");
}

#[test]
fn unknown_table_is_rejected() {
    let message = error(&format!("{MINIMAL}\n[extras]\nx = 1\n"));
    assert!(message.contains("extras"), "{message}");
}

#[test]
fn unknown_platform_key_is_rejected() {
    let message = error(&format!("{MINIMAL}\n[platforms.linux]\nflatpak = true\n"));
    assert!(message.contains("flatpak"), "{message}");
}

#[test]
fn unknown_platform_is_rejected() {
    let message = error(&format!("{MINIMAL}\n[platforms.tvos]\nminimum = \"1\"\n"));
    assert!(message.contains("tvos"), "{message}");
}

#[test]
fn unknown_permission_is_rejected() {
    let message = error(&format!("{MINIMAL}\n[permissions]\nmicrophones = \"x\"\n"));
    assert!(message.contains("microphones"), "{message}");
}

#[test]
fn missing_app_table_is_reported() {
    let message = error("[icon]\nsource = \"icon.png\"\n");
    assert!(message.contains("app"), "{message}");
}

#[test]
fn missing_icon_source_is_reported() {
    let message = error(&MINIMAL.replace("source = \"icon.png\"", "dark = \"d.png\""));
    assert!(message.contains("source"), "{message}");
}

#[test]
fn wrong_type_is_reported_with_its_line() {
    let message = error(&MINIMAL.replace("version = \"1.0.0\"", "version = 1"));
    assert!(message.contains("line 5"), "{message}");
}

#[test]
fn invalid_id_names_the_field() {
    let message = error(&MINIMAL.replace("com.example.notes", "notes"));
    assert!(message.starts_with("[app] id:"), "{message}");
}

#[test]
fn id_with_hyphen_gets_an_android_id_with_underscore() {
    let manifest = parse(&MINIMAL.replace("com.example.notes", "com.example.my-notes")).unwrap();
    assert_eq!(
        manifest.platforms.android_application_id,
        "com.example.my_notes"
    );
}

#[test]
fn id_with_digit_segment_needs_an_android_override() {
    let message = error(&MINIMAL.replace("com.example.notes", "com.example.2d"));
    assert!(message.contains("application_id"), "{message}");
}

#[test]
fn android_override_is_used_and_validated() {
    let text = format!(
        "{}\n[platforms.android]\napplication_id = \"com.example.twod\"\n",
        MINIMAL.replace("com.example.notes", "com.example.2d")
    );
    assert_eq!(
        parse(&text).unwrap().platforms.android_application_id,
        "com.example.twod"
    );
    let bad = format!("{MINIMAL}\n[platforms.android]\napplication_id = \"com.example.my-app\"\n");
    assert!(error(&bad).starts_with("[platforms.android] application_id"));
}

#[test]
fn name_with_newline_is_rejected() {
    let message = error(&MINIMAL.replace("\"Notes\"", "\"No\\ntes\""));
    assert!(message.starts_with("[app] name:"), "{message}");
}

#[test]
fn name_with_bidi_override_is_rejected() {
    let message = error(&MINIMAL.replace("\"Notes\"", "\"No\\u202Etes\""));
    assert!(message.contains("U+202E"), "{message}");
}

#[test]
fn hostile_but_printable_name_is_accepted() {
    let name = r#"Tom & "Jerry" <script>'; rm -rf / 🚀"#;
    let text = MINIMAL.replace("name = \"Notes\"", &format!("name = '''{name}'''"));
    assert_eq!(parse(&text).unwrap().app.name, name);
}

#[test]
fn version_comes_from_defaults_when_missing() {
    let text = MINIMAL.replace("version = \"1.0.0\"\n", "");
    let defaults = Defaults {
        version: Some("2.3.4".into()),
        executable: Some("notes-app".into()),
    };
    let manifest = Manifest::parse(&text, Path::new("x"), &defaults).unwrap();
    assert_eq!(manifest.app.version.text, "2.3.4");
    assert_eq!(manifest.app.executable, "notes-app");
}

#[test]
fn explicit_version_wins_over_defaults() {
    let defaults = Defaults {
        version: Some("9.9.9".into()),
        executable: None,
    };
    let manifest = Manifest::parse(MINIMAL, Path::new("x"), &defaults).unwrap();
    assert_eq!(manifest.app.version.text, "1.0.0");
}

#[test]
fn missing_version_without_defaults_says_what_to_do() {
    let message = error(&MINIMAL.replace("version = \"1.0.0\"\n", ""));
    assert!(message.contains("version = \"1.0.0\""), "{message}");
}

#[test]
fn bad_version_from_defaults_names_its_source() {
    let text = MINIMAL.replace("version = \"1.0.0\"\n", "");
    let defaults = Defaults {
        version: Some("1.0.0.0".into()),
        executable: None,
    };
    let message = Manifest::parse(&text, Path::new("x"), &defaults)
        .unwrap_err()
        .to_string();
    assert!(message.contains("from Cargo.toml"), "{message}");
}

#[test]
fn build_must_be_positive() {
    assert!(error(&with_app("build = 0")).starts_with("[app] build"));
    assert!(error(&with_app("build = -5")).starts_with("[app] build"));
}

#[test]
fn build_above_android_limit_is_rejected() {
    assert!(error(&with_app("build = 2100000001")).contains("2100000000"));
}

#[test]
fn build_is_kept() {
    assert_eq!(parse(&with_app("build = 42")).unwrap().app.build, 42);
}

#[test]
fn category_parses_kebab_case() {
    let manifest = parse(&with_app("category = \"developer-tools\"")).unwrap();
    assert_eq!(manifest.app.category, Some(Category::DeveloperTools));
}

#[test]
fn unknown_category_lists_the_choices() {
    let message = error(&with_app("category = \"toys\""));
    assert!(
        message.contains("toys") && message.contains("productivity"),
        "{message}"
    );
}

#[test]
fn accent_must_be_hex() {
    assert!(error(&with_app("accent = \"blue\"")).starts_with("[app] accent"));
    assert_eq!(
        parse(&with_app("accent = \"#0A84FF\"")).unwrap().app.accent,
        Some([0x0A, 0x84, 0xFF])
    );
}

#[test]
fn executable_is_validated() {
    assert!(error(&with_app("executable = \"my app\"")).starts_with("[app] executable"));
}

#[test]
fn executable_default_from_id_is_validated() {
    // The last segment "x-" is not a valid executable name on its own.
    let message = error(&MINIMAL.replace("com.example.notes", "com.example.-x"));
    assert!(message.contains("executable"), "{message}");
}

#[test]
fn homepage_license_and_release_date_are_validated() {
    assert!(error(&with_app("homepage = \"http://x.com\"")).starts_with("[app] homepage"));
    assert!(error(&with_app("license = \"MIT; x\"")).starts_with("[app] license"));
    assert!(error(&with_app("release_date = \"2026-02-30x\"")).starts_with("[app] release_date"));
}

#[test]
fn absolute_icon_path_is_rejected() {
    let message = error(&MINIMAL.replace("\"icon.png\"", "\"/etc/icon.png\""));
    assert!(
        message.starts_with("[icon] source") && message.contains("relative"),
        "{message}"
    );
}

#[test]
fn windows_drive_icon_path_is_rejected() {
    assert!(error(&MINIMAL.replace("\"icon.png\"", "'C:\\icon.png'")).starts_with("[icon] source"));
}

#[test]
fn linux_svg_needs_svg_extension() {
    assert!(error(&with_icon("linux_svg = \"icon.png\"")).starts_with("[icon] linux_svg"));
}

#[test]
fn symbols_are_named_symbolic_svgs_listed_once() {
    let manifest = parse(&with_icon(
        "symbols = [\"icons/school-symbolic.svg\", \"money-symbolic.svg\"]",
    ))
    .unwrap();
    assert_eq!(
        manifest.icon.symbols,
        [
            PathBuf::from("icons/school-symbolic.svg"),
            PathBuf::from("money-symbolic.svg")
        ]
    );
    assert!(parse(MINIMAL).unwrap().icon.symbols.is_empty());
    for bad in [
        "school.svg",
        "school-symbolic.png",
        "/abs/school-symbolic.svg",
        "café-symbolic.svg",
    ] {
        let message = error(&with_icon(&format!("symbols = [\"{bad}\"]")));
        assert!(message.starts_with("[icon] symbols"), "{bad}: {message}");
    }
    let message = error(&with_icon(
        "symbols = [\"a/school-symbolic.svg\", \"b/school-symbolic.svg\"]",
    ));
    assert!(message.contains("listed twice"), "{message}");
}

#[test]
fn android_inset_range_is_checked() {
    assert!(error(&with_icon("android_inset = 37")).starts_with("[icon] android_inset"));
    assert!(error(&with_icon("android_inset = -1")).starts_with("[icon] android_inset"));
    assert_eq!(
        parse(&with_icon("android_inset = 0"))
            .unwrap()
            .icon
            .android_inset,
        0
    );
}

#[test]
fn background_must_be_hex() {
    assert!(error(&with_icon("background = \"#12345\"")).starts_with("[icon] background"));
}

#[test]
fn schemes_are_validated() {
    let text = format!("{MINIMAL}\n[urls]\nschemes = [\"notes\", \"https\"]\n");
    let message = error(&text);
    assert!(
        message.starts_with("[urls] schemes") && message.contains("reserved"),
        "{message}"
    );
}

#[test]
fn duplicate_schemes_are_rejected() {
    let text = format!("{MINIMAL}\n[urls]\nschemes = [\"notes\", \"notes\"]\n");
    assert!(error(&text).contains("twice"));
}

#[test]
fn app_links_parse_into_host_and_path() {
    let text = format!(
        "{MINIMAL}\n[urls]\nlinks = [\"https://example.com/open/\", \"https://www.example.com\"]\n"
    );
    let links = parse(&text).unwrap().app_links;
    assert_eq!(
        links
            .iter()
            .map(|link| (link.host.as_str(), link.path.as_str()))
            .collect::<Vec<_>>(),
        [("example.com", "/open/"), ("www.example.com", "/")]
    );
}

#[test]
fn app_links_are_validated_and_unique() {
    for bad in [
        "http://example.com/",
        "https://Example.com/",
        "https://example.com:8443/",
        "https://localhost/",
        "https://example.com/open",
        "https://example.com/open/?q=1",
        "https://example.com/../",
    ] {
        let text = format!("{MINIMAL}\n[urls]\nlinks = [{bad:?}]\n");
        assert!(error(&text).starts_with("[urls] links"), "{bad}");
    }
    let twice = format!(
        "{MINIMAL}\n[urls]\nlinks = [\"https://example.com/a/\", \"https://example.com/a/\"]\n"
    );
    assert!(error(&twice).contains("twice"));
}

#[test]
fn background_refresh_is_off_unless_asked() {
    assert!(!parse(MINIMAL).unwrap().background.refresh);
    let text = format!("{MINIMAL}\n[background]\nrefresh = true\n");
    assert!(parse(&text).unwrap().background.refresh);
}

#[test]
fn documents_are_parsed_with_slugs_and_default_role() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"Notes Document\"\nextensions = [\"notes\"]\nmime = \"application/x-notes\"\n"
    );
    let document = &parse(&text).unwrap().documents[0];
    assert_eq!(document.slug, "notes-document");
    assert_eq!(document.role, DocumentRole::Viewer);
}

#[test]
fn document_errors_name_the_document() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"A\"\nextensions = [\"a\"]\nmime = \"text/plain\"\n\n[[documents]]\nname = \"B\"\nextensions = [\".b\"]\nmime = \"text/plain\"\n"
    );
    assert!(error(&text).starts_with("[[documents]] #2 extensions"));
}

#[test]
fn document_without_extensions_is_rejected() {
    let text =
        format!("{MINIMAL}\n[[documents]]\nname = \"A\"\nextensions = []\nmime = \"text/plain\"\n");
    assert!(error(&text).contains("at least one extension"));
}

#[test]
fn document_with_bad_role_is_rejected() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"A\"\nextensions = [\"a\"]\nmime = \"text/plain\"\nrole = \"owner\"\n"
    );
    assert!(error(&text).contains("owner"));
}

#[test]
fn document_with_bad_uti_is_rejected() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"A\"\nextensions = [\"a\"]\nmime = \"text/plain\"\nuti = \"plain text\"\n"
    );
    assert!(error(&text).starts_with("[[documents]] #1 uti"));
}

#[test]
fn documents_sharing_an_extension_are_rejected() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"A\"\nextensions = [\"a\"]\nmime = \"text/plain\"\n\n[[documents]]\nname = \"B\"\nextensions = [\"a\"]\nmime = \"text/plain\"\n"
    );
    assert!(error(&text).contains("earlier document type"));
}

#[test]
fn documents_with_the_same_slug_are_rejected() {
    let text = format!(
        "{MINIMAL}\n[[documents]]\nname = \"My Doc\"\nextensions = [\"a\"]\nmime = \"text/plain\"\n\n[[documents]]\nname = \"my-doc\"\nextensions = [\"b\"]\nmime = \"text/plain\"\n"
    );
    assert!(error(&text).contains("rename one"));
}

#[test]
fn permission_text_is_single_line() {
    let text = format!("{MINIMAL}\n[permissions]\ncamera = \"\"\"a\nb\"\"\"\n");
    assert!(error(&text).starts_with("[permissions] camera"));
}

#[test]
fn macos_minimum_is_validated() {
    let text = format!("{MINIMAL}\n[platforms.macos]\nminimum = \"latest\"\n");
    assert!(error(&text).starts_with("[platforms.macos] minimum"));
}

#[test]
fn ios_minimum_is_validated() {
    let text = format!("{MINIMAL}\n[platforms.ios]\nminimum = \"26.x\"\n");
    assert!(error(&text).starts_with("[platforms.ios] minimum"));
}

#[test]
fn android_min_sdk_below_library_minimum_is_rejected() {
    let text = format!("{MINIMAL}\n[platforms.android]\nmin_sdk = 26\n");
    assert!(error(&text).contains("API 31"));
}

#[test]
fn msix_publisher_is_validated() {
    let text = format!("{MINIMAL}\n[platforms.windows]\nmsix_publisher = \"Example\"\n");
    assert!(error(&text).starts_with("[platforms.windows] msix_publisher"));
}

#[test]
fn empty_platform_tables_are_accepted() {
    let text = format!("{MINIMAL}\n[platforms.windows]\n\n[platforms.linux]\n");
    assert!(parse(&text).is_ok());
}

#[test]
fn defaults_read_package_name_and_version() {
    let dir = std::env::temp_dir().join(format!("ng-app-defaults-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"notes\"\nversion = \"0.4.0\"\n",
    )
    .unwrap();
    let defaults = Defaults::from_cargo_toml(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(defaults.version.as_deref(), Some("0.4.0"));
    assert_eq!(defaults.executable.as_deref(), Some("notes"));
}

#[test]
fn defaults_follow_a_workspace_inherited_version() {
    let root = std::env::temp_dir().join(format!("ng-app-defaults-ws-{}", std::process::id()));
    let member = root.join("crates/notes");
    std::fs::create_dir_all(&member).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"2.3.1\"\n",
    )
    .unwrap();
    // A Cargo.toml between the member and the root that is not a workspace is passed over.
    std::fs::write(
        root.join("crates/Cargo.toml"),
        "[package]\nname = \"other\"\n",
    )
    .unwrap();
    std::fs::write(
        member.join("Cargo.toml"),
        "[package]\nname = \"notes\"\nversion.workspace = true\n",
    )
    .unwrap();
    let defaults = Defaults::from_cargo_toml(&member);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(defaults.version.as_deref(), Some("2.3.1"));
    assert_eq!(defaults.executable.as_deref(), Some("notes"));
}

#[test]
fn defaults_follow_an_explicit_workspace_path() {
    let root = std::env::temp_dir().join(format!("ng-app-defaults-wsp-{}", std::process::id()));
    let member = root.join("apps/notes");
    std::fs::create_dir_all(root.join("ws")).unwrap();
    std::fs::create_dir_all(&member).unwrap();
    std::fs::write(
        root.join("ws/Cargo.toml"),
        "[workspace]\n\n[workspace.package]\nversion = \"5.0.0\"\n",
    )
    .unwrap();
    std::fs::write(
        member.join("Cargo.toml"),
        "[package]\nname = \"notes\"\nworkspace = \"../../ws\"\nversion = { workspace = true }\n",
    )
    .unwrap();
    let defaults = Defaults::from_cargo_toml(&member);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(defaults.version.as_deref(), Some("5.0.0"));
}

#[test]
fn defaults_without_a_workspace_version_leave_it_missing() {
    let dir = std::env::temp_dir().join(format!("ng-app-defaults-nows-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"notes\"\nversion.workspace = true\n",
    )
    .unwrap();
    let defaults = Defaults::from_cargo_toml(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(defaults.version, None);
}

#[test]
fn long_description_becomes_paragraphs() {
    let text = MINIMAL.replace(
        "version = \"1.0.0\"",
        "version = \"1.0.0\"\nlong_description = \"\"\"\nFirst line\n  wraps here.\n\n\nSecond.\n\"\"\"",
    );
    let manifest = parse(&text).unwrap();
    assert_eq!(
        manifest.app.long_description,
        ["First line wraps here.", "Second."]
    );
    assert!(parse(MINIMAL).unwrap().app.long_description.is_empty());
}

#[test]
fn long_description_rejects_blank_long_and_hidden_text() {
    for (value, expect) in [
        ("'''  \n  '''", "must not be empty"),
        ("'''a\u{202E}b'''", "paragraph 1"),
        ("'''ok\n\nbad\tx'''", "paragraph 2"),
    ] {
        let text = MINIMAL.replace(
            "version = \"1.0.0\"",
            &format!("version = \"1.0.0\"\nlong_description = {value}"),
        );
        let message = parse(&text).unwrap_err().to_string();
        assert!(message.contains("[app] long_description"), "{message}");
        assert!(message.contains(expect), "{value}: {message}");
    }
    let long = "x".repeat(4001);
    let text = MINIMAL.replace(
        "version = \"1.0.0\"",
        &format!("version = \"1.0.0\"\nlong_description = \"{long}\""),
    );
    assert!(parse(&text).unwrap_err().to_string().contains("4000"));
}

#[test]
fn load_reports_a_missing_file() {
    let message = Manifest::load(
        Path::new("/nonexistent/NativeApp.toml"),
        &Defaults::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(message.contains("could not read the manifest"), "{message}");
}

#[test]
fn category_maps_to_every_platform() {
    assert_eq!(
        Category::Photography.apple(),
        "public.app-category.photography"
    );
    assert_eq!(
        Category::Photography.freedesktop(),
        ["Graphics", "Photography"]
    );
    assert_eq!(Category::Photography.android(), Some("image"));
    assert_eq!(Category::DeveloperTools.android(), None);
}
