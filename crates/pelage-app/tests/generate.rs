//! End to end: the fixture manifest generates the expected files, the text files match the
//! goldens, output is deterministic, and hostile text stays escaped.
//!
//! Regenerate the goldens after an intended change with
//! `NG_WRITE_GOLDEN=1 cargo test -p pelage-app --test generate`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use pelage_app::image::Rgba;
use pelage_app::{Defaults, Manifest, Platform, icns, ico, res};
use std::path::{Path, PathBuf};

const FIXTURE: &str = include_str!("fixtures/full/NativeApp.toml");
const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"7\" fill=\"#1E6FD9\"/></svg>\n";

fn write_golden() -> bool {
    std::env::var_os("NG_WRITE_GOLDEN").is_some_and(|value| value == "1")
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// A fresh directory under the target dir's temp space.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ng-app-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 1024 icon with a transparent margin, a gradient and a disc, so resizing has edges to keep.
fn icon(seed: u8) -> Rgba {
    let mut image = Rgba::filled(1024, 1024, [0, 0, 0, 0]);
    for y in 0..1024u32 {
        for x in 0..1024u32 {
            let i = (y as usize * 1024 + x as usize) * 4;
            let inside = (64..960).contains(&x) && (64..960).contains(&y);
            if inside {
                let (dx, dy) = (x as i32 - 512, y as i32 - 512);
                let disc = dx * dx + dy * dy < 250 * 250;
                image.pixels[i..i + 4].copy_from_slice(&if disc {
                    [255, 255, 255, 255]
                } else {
                    [(x / 4) as u8 ^ seed, (y / 4) as u8, 200, 255]
                });
            }
        }
    }
    image
}

/// Copies the fixture manifest with `text` into a fresh directory with its icons.
fn project(name: &str, text: &str) -> PathBuf {
    let dir = temp(name);
    std::fs::write(dir.join("NativeApp.toml"), text).unwrap();
    std::fs::write(dir.join("icon.png"), icon(0).to_png()).unwrap();
    std::fs::write(dir.join("icon-dark.png"), icon(0x55).to_png()).unwrap();
    std::fs::write(dir.join("icon-tinted.png"), icon(0xAA).to_png()).unwrap();
    std::fs::write(dir.join("icon.svg"), SVG).unwrap();
    dir
}

fn generate_into(dir: &Path, out: &Path) -> Vec<PathBuf> {
    let manifest = Manifest::load(&dir.join("NativeApp.toml"), &Defaults::default()).unwrap();
    pelage_app::generate(&manifest, dir, out, &Platform::ALL).unwrap()
}

fn is_text(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some(
            "plist"
                | "entitlements"
                | "json"
                | "xml"
                | "rc"
                | "manifest"
                | "desktop"
                | "properties"
                | "svg"
        )
    )
}

/// Generated once per process and shared by the tests that only read it.
fn full_output() -> &'static (PathBuf, Vec<PathBuf>) {
    static OUTPUT: std::sync::OnceLock<(PathBuf, Vec<PathBuf>)> = std::sync::OnceLock::new();
    OUTPUT.get_or_init(|| {
        let dir = project("full", FIXTURE);
        let out = dir.join("out");
        let files = generate_into(&dir, &out);
        (out, files)
    })
}

fn check_golden(relative: &str, actual: &str) {
    let path = golden_dir().join(relative);
    if write_golden() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing; run with NG_WRITE_GOLDEN=1", path.display()));
    assert_eq!(
        actual, expected,
        "{relative} drifted from its golden; if intended, run with NG_WRITE_GOLDEN=1"
    );
}

#[test]
fn generates_exactly_the_expected_file_list() {
    let (_, files) = full_output();
    let list: String = files.iter().map(|f| format!("{}\n", f.display())).collect();
    check_golden("files.txt", &list);
}

#[test]
fn text_outputs_match_their_goldens() {
    let (out, files) = full_output();
    for file in files.iter().filter(|f| is_text(f)) {
        let actual = std::fs::read_to_string(out.join(file)).unwrap();
        check_golden(&format!("full/{}", file.display()), &actual);
    }
}

#[test]
fn output_is_byte_for_byte_deterministic() {
    let (out, files) = full_output();
    let dir = project("again", FIXTURE);
    let again = dir.join("out");
    let files_again = generate_into(&dir, &again);
    assert_eq!(files, &files_again);
    for file in files {
        assert!(
            std::fs::read(out.join(file)).unwrap() == std::fs::read(again.join(file)).unwrap(),
            "{} differs between runs",
            file.display()
        );
    }
}

#[test]
fn icns_holds_every_size_as_png() {
    let (out, _) = full_output();
    let bytes = std::fs::read(out.join("macos/AppIcon.icns")).unwrap();
    let entries = icns::parse(&bytes).unwrap();
    assert_eq!(entries.len(), icns::ENTRIES.len());
    for ((kind, data), (expected_kind, size)) in entries.iter().zip(icns::ENTRIES) {
        assert_eq!(kind, *expected_kind);
        assert_eq!(
            png_size(data),
            (*size, *size),
            "{}",
            String::from_utf8_lossy(kind)
        );
    }
}

#[test]
fn ico_holds_every_size_as_png() {
    let (out, _) = full_output();
    let bytes = std::fs::read(out.join("windows/app.ico")).unwrap();
    let entries = ico::parse(&bytes).unwrap();
    let sizes: Vec<u32> = entries.iter().map(|e| e.size).collect();
    assert_eq!(sizes, ico::SIZES);
    for entry in &entries {
        assert_eq!(entry.bits, 32);
        assert_eq!(png_size(entry.data), (entry.size, entry.size));
    }
}

#[test]
fn res_holds_icons_group_version_and_manifest() {
    let (out, _) = full_output();
    let bytes = std::fs::read(out.join("windows/app.res")).unwrap();
    let entries = res::parse(&bytes).unwrap();
    let kinds: Vec<u16> = entries.iter().map(|e| e.kind).collect();
    let mut expected = vec![0];
    expected.extend(std::iter::repeat_n(res::RT_ICON, ico::SIZES.len()));
    expected.extend([res::RT_GROUP_ICON, res::RT_VERSION, res::RT_MANIFEST]);
    assert_eq!(kinds, expected);
    let manifest = std::fs::read(out.join("windows/app.manifest")).unwrap();
    assert_eq!(entries.last().unwrap().data, manifest.as_slice());
    let ico_bytes = std::fs::read(out.join("windows/app.ico")).unwrap();
    let ico_entries = ico::parse(&ico_bytes).unwrap();
    for (entry, ico_entry) in entries[1..=ico::SIZES.len()].iter().zip(&ico_entries) {
        assert_eq!(entry.data, ico_entry.data);
    }
}

#[test]
fn res_without_manifest_has_no_manifest_entry() {
    let (out, _) = full_output();
    let bytes = std::fs::read(out.join("windows/app-no-manifest.res")).unwrap();
    let entries = res::parse(&bytes).unwrap();
    assert!(entries.iter().all(|e| e.kind != res::RT_MANIFEST));
    assert!(entries.iter().any(|e| e.kind == res::RT_VERSION));
}

#[test]
fn ios_light_icon_is_opaque() {
    let (out, _) = full_output();
    for file in [
        "ios/Assets.xcassets/AppIcon.appiconset/AppIcon.png",
        "ios/bundle/AppIcon60x60@3x.png",
    ] {
        assert!(decode(&out.join(file)).is_opaque(), "{file}");
    }
}

#[test]
fn android_foreground_keeps_the_art_inside_the_safe_zone() {
    let (out, _) = full_output();
    let image = decode(&out.join("android/res/drawable-xxxhdpi/ic_launcher_foreground.png"));
    assert_eq!((image.width, image.height), (432, 432));
    // 21 dp of 108 at 4x is 84 px of transparent margin on each side.
    assert_eq!(image.pixel(83, 216)[3], 0);
    assert_eq!(image.pixel(216, 83)[3], 0);
    assert!(image.pixel(216, 216)[3] > 0);
}

#[test]
fn android_notification_icon_is_a_white_mask() {
    let (out, _) = full_output();
    for (folder, size) in [("drawable", 24), ("drawable-xxxhdpi", 96)] {
        let image = decode(&out.join(format!("android/res/{folder}/ic_stat_notify.png")));
        assert_eq!((image.width, image.height), (size, size), "{folder}");
        assert!(
            image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [255, 255, 255])
        );
        assert_eq!(image.pixel(0, 0)[3], 0, "{folder}");
        assert_eq!(image.pixel(size / 2, size / 2)[3], 255, "{folder}");
    }
}

#[test]
fn an_opaque_source_without_a_tinted_icon_keeps_the_librarys_notification_icon() {
    let dir = temp("opaque");
    std::fs::write(
        dir.join("NativeApp.toml"),
        "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nversion = \"1.0.0\"\n\n[icon]\nsource = \"icon.png\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("icon.png"),
        Rgba::filled(1024, 1024, [30, 110, 217, 255]).to_png(),
    )
    .unwrap();
    let files = generate_into(&dir, &dir.join("out"));
    assert!(!files.iter().any(|f| f.ends_with("ic_stat_notify.png")));
    assert!(files.iter().any(|f| f.ends_with("ic_launcher.png")));
}

#[test]
fn every_png_has_the_size_its_name_says() {
    let (out, files) = full_output();
    for file in files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "png"))
    {
        let name = file.to_string_lossy();
        let (width, height) = png_size(&std::fs::read(out.join(file)).unwrap());
        if let Some(size) = name.split('/').find_map(|part| {
            part.split_once('x')
                .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        }) {
            assert_eq!((width, height), size, "{name}");
        }
        if let Some(size) = name
            .split("targetsize-")
            .nth(1)
            .and_then(|rest| rest.split(['.', '_']).next()?.parse::<u32>().ok())
        {
            assert_eq!((width, height), (size, size), "{name}");
        }
    }
}

#[test]
fn hostile_text_is_escaped_in_every_format() {
    let hostile_name = r#"Tom & "Jerry" <b>'; rm -rf / 🚀"#;
    let text = FIXTURE
        .replace(
            "name = \"Field Notes\"",
            &format!("name = '''{hostile_name}'''"),
        )
        .replace(
            "description = \"Notes that sync across your devices.\"",
            r#"description = '''A </p><script>x</script> & "quoted" \ back'''"#,
        )
        .replace(
            "publisher = \"Example Ltd\"",
            r#"publisher = '''Ex"ample <&> Ltd'''"#,
        );
    let dir = project("hostile", &text);
    let out = dir.join("out");
    generate_into(&dir, &out);
    let read = |file: &str| std::fs::read_to_string(out.join(file)).unwrap();

    let escaped = "Tom &amp; &quot;Jerry&quot; &lt;b&gt;&apos;; rm -rf / 🚀";
    for file in [
        "macos/Info.plist",
        "ios/Info.plist",
        "windows/msix/AppxManifest.xml",
        "linux/com.example.field-notes.metainfo.xml",
    ] {
        let contents = read(file);
        assert!(contents.contains(escaped), "{file}:\n{contents}");
        assert!(
            !contents.contains("<b>") && !contents.contains("<script>"),
            "{file}"
        );
    }

    let desktop = read("linux/com.example.field-notes.desktop");
    assert!(
        desktop.contains(&format!("Name={hostile_name}\n")),
        "{desktop}"
    );
    assert!(
        desktop.contains("Comment=A </p><script>x</script> & \"quoted\" \\\\ back\n"),
        "{desktop}"
    );
    assert_eq!(
        desktop.lines().filter(|l| l.starts_with("Name=")).count(),
        1
    );

    let rc = read("windows/app.rc");
    assert!(
        rc.contains(r#"VALUE "ProductName", "Tom & ""Jerry"" <b>'; rm -rf / 🚀""#),
        "{rc}"
    );
    assert!(
        rc.contains(r#"VALUE "CompanyName", "Ex""ample <&> Ltd""#),
        "{rc}"
    );

    let strings = read("android/res/values/strings.xml");
    assert!(
        strings.contains(r#">Tom &amp; \&quot;Jerry\&quot; &lt;b&gt;\'; rm -rf / 🚀</string>"#),
        "{strings}"
    );
    let properties = read("android/app.properties");
    assert!(
        properties
            .lines()
            .any(|l| l.starts_with("label=Tom & \"Jerry\" <b>'; rm -rf / \\uD83D\\uDE80")),
        "{properties}"
    );
}

#[test]
fn minimal_manifest_generates_without_optional_files() {
    let dir = temp("minimal");
    std::fs::write(
        dir.join("NativeApp.toml"),
        "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nversion = \"1.0.0\"\n\n[icon]\nsource = \"icon.png\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("icon.png"), icon(0).to_png()).unwrap();
    let files = generate_into(&dir, &dir.join("out"));
    let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    assert!(names.contains(&"linux/com.example.notes.desktop".to_string()));
    assert!(names.contains(&"android/res/drawable-xhdpi/ic_stat_notify.png".to_string()));
    assert!(!names.iter().any(|n| n.contains("Dark")
        || n.contains("monochrome")
        || n.contains("mime/")
        || n.ends_with(".svg")
        || n.contains("AccentColor")));
}

#[test]
fn symbols_install_into_hicolors_symbolic_apps() {
    let dir = temp("symbols");
    std::fs::write(
        dir.join("NativeApp.toml"),
        "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nversion = \"1.0.0\"\n\n[icon]\nsource = \"icon.png\"\nsymbols = [\"glyphs/school-symbolic.svg\"]\n",
    )
    .unwrap();
    std::fs::write(dir.join("icon.png"), icon(0).to_png()).unwrap();
    std::fs::create_dir_all(dir.join("glyphs")).unwrap();
    std::fs::write(dir.join("glyphs/school-symbolic.svg"), SVG).unwrap();
    let manifest = Manifest::load(&dir.join("NativeApp.toml"), &Defaults::default()).unwrap();
    let files =
        pelage_app::generate(&manifest, &dir, &dir.join("out"), &[Platform::Linux]).unwrap();
    let installed = "linux/icons/hicolor/symbolic/apps/school-symbolic.svg";
    assert!(files.contains(&PathBuf::from(installed)), "{files:?}");
    assert_eq!(
        std::fs::read(dir.join("out").join(installed)).unwrap(),
        SVG.as_bytes()
    );

    std::fs::write(
        dir.join("glyphs/school-symbolic.svg"),
        "<svg><script/></svg>",
    )
    .unwrap();
    let error = pelage_app::check(&manifest, &dir).unwrap_err().to_string();
    assert!(error.starts_with("[icon] symbols"), "{error}");
}

#[test]
fn icon_outside_the_manifest_directory_is_refused() {
    let dir = temp("escape");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(dir.join("icon.png"), icon(0).to_png()).unwrap();
    std::fs::write(
        app.join("NativeApp.toml"),
        "[app]\nname = \"Notes\"\nid = \"com.example.notes\"\nversion = \"1.0.0\"\n\n[icon]\nsource = \"../icon.png\"\n",
    )
    .unwrap();
    let manifest = Manifest::load(&app.join("NativeApp.toml"), &Defaults::default()).unwrap();
    let error =
        pelage_app::generate(&manifest, &app, &app.join("out"), &[Platform::Linux]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("outside the manifest's directory"),
        "{error}"
    );
    assert!(!app.join("out").exists());
}

#[test]
fn only_the_requested_platforms_are_written() {
    let dir = project("one-platform", FIXTURE);
    let manifest = Manifest::load(&dir.join("NativeApp.toml"), &Defaults::default()).unwrap();
    let files =
        pelage_app::generate(&manifest, &dir, &dir.join("out"), &[Platform::Macos]).unwrap();
    assert_eq!(
        files,
        [
            PathBuf::from("macos/App.entitlements"),
            PathBuf::from("macos/AppIcon.icns"),
            PathBuf::from("macos/Info.plist")
        ]
    );
}

#[test]
fn check_validates_icons_without_writing() {
    let dir = project("check", FIXTURE);
    let manifest = Manifest::load(&dir.join("NativeApp.toml"), &Defaults::default()).unwrap();
    pelage_app::check(&manifest, &dir).unwrap();
    std::fs::write(dir.join("icon-dark.png"), b"nope").unwrap();
    let error = pelage_app::check(&manifest, &dir).unwrap_err().to_string();
    assert!(error.starts_with("[icon] dark"), "{error}");
}

fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (word(16), word(20))
}

fn decode(path: &Path) -> Rgba {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buffer).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    Rgba {
        width: info.width,
        height: info.height,
        pixels: buffer,
    }
}
