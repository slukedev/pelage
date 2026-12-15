//! `NativeApp.toml`: the schema, parsing and validation.

use crate::error::{Error, Result};
use crate::validate::{self, Version};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The manifest's file name.
pub const FILE_NAME: &str = "NativeApp.toml";

/// Values the manifest may leave out, supplied by whoever loads it.
///
/// A build script fills them from Cargo (`CARGO_PKG_VERSION`, `CARGO_PKG_NAME`); the CLI reads
/// the `Cargo.toml` next to the manifest. An explicit value in the manifest always wins.
#[derive(Clone, Debug, Default)]
pub struct Defaults {
    /// Used when `[app] version` is missing.
    pub version: Option<String>,
    /// Used when `[app] executable` is missing.
    pub executable: Option<String>,
}

impl Defaults {
    /// Reads `[package] version` and `[package] name` from the `Cargo.toml` in `dir`, if there
    /// is one. `version.workspace = true` takes `[workspace.package] version` from the workspace
    /// root: the `package.workspace` path when set, else the nearest ancestor with `[workspace]`.
    pub fn from_cargo_toml(dir: &Path) -> Self {
        let Some(package) =
            read_toml(&dir.join("Cargo.toml")).and_then(|cargo| cargo.get("package").cloned())
        else {
            return Self::default();
        };
        let version = match package.get("version") {
            Some(toml::Value::String(text)) => Some(text.clone()),
            Some(toml::Value::Table(table))
                if table.get("workspace") == Some(&toml::Value::Boolean(true)) =>
            {
                let root = match package.get("workspace") {
                    Some(toml::Value::String(path)) => Some(dir.join(path)),
                    _ => workspace_root(dir),
                };
                root.and_then(|root| workspace_version(&root))
            }
            _ => None,
        };
        Self {
            version,
            executable: package
                .get("name")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
        }
    }
}

fn read_toml(path: &Path) -> Option<toml::Table> {
    let text = std::fs::read_to_string(path).ok()?;
    text.parse::<toml::Table>().ok()
}

/// The nearest directory above `dir` whose `Cargo.toml` has a `[workspace]` table.
fn workspace_root(dir: &Path) -> Option<PathBuf> {
    let dir = std::path::absolute(dir).ok()?;
    dir.ancestors()
        .skip(1)
        .find(|ancestor| {
            read_toml(&ancestor.join("Cargo.toml"))
                .is_some_and(|cargo| cargo.contains_key("workspace"))
        })
        .map(Path::to_path_buf)
}

fn workspace_version(root: &Path) -> Option<String> {
    let cargo = read_toml(&root.join("Cargo.toml"))?;
    cargo
        .get("workspace")?
        .get("package")?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

/// A validated `NativeApp.toml`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Manifest {
    /// `[app]`.
    pub app: App,
    /// `[icon]`.
    pub icon: Icon,
    /// `[urls] schemes`: lowercase, validated, unique, in the order written.
    pub url_schemes: Vec<String>,
    /// `[urls] links`: https links the app claims, unique, in the order written.
    pub app_links: Vec<AppLink>,
    /// `[background]`.
    pub background: Background,
    /// `[[documents]]`.
    pub documents: Vec<DocumentType>,
    /// `[permissions]`.
    pub permissions: Permissions,
    /// `[platforms.*]`.
    pub platforms: Platforms,
}

/// An https link prefix the app opens instead of the browser: an Apple universal link and an
/// Android App Link. The site must vouch for the app (`apple-app-site-association`,
/// `assetlinks.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppLink {
    /// Lowercase host name, such as `example.com`.
    pub host: String,
    /// Path prefix, starting and ending with `/`; `/` claims the whole host.
    pub path: String,
}

/// `[background]`: work the system runs while the app is in the background.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Background {
    /// `refresh`: the app schedules `pelage::system`'s background refresh. iOS lists
    /// `<id>.refresh` in `BGTaskSchedulerPermittedIdentifiers` and adds the `fetch` mode.
    pub refresh: bool,
}

/// `[app]`: identity and metadata.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct App {
    /// The name people see.
    pub name: String,
    /// Reverse-DNS id: bundle identifier, desktop file id, MSIX identity.
    pub id: String,
    /// The marketing version.
    pub version: Version,
    /// The build number: `CFBundleVersion` and Android `versionCode`.
    pub build: u32,
    /// Company or person publishing the app.
    pub publisher: Option<String>,
    /// One line describing the app.
    pub description: Option<String>,
    /// `[app] long_description`: paragraphs describing the app in full, for AppStream and store
    /// listings. Empty when absent.
    pub long_description: Vec<String>,
    /// Store and launcher category.
    pub category: Option<Category>,
    /// Copyright line.
    pub copyright: Option<String>,
    /// Accent colour.
    pub accent: Option<[u8; 3]>,
    /// The executable's file name, without `.exe`.
    pub executable: String,
    /// SPDX license expression of the project.
    pub license: Option<String>,
    /// The project's homepage, `https` only.
    pub homepage: Option<String>,
    /// Release date of this version, `YYYY-MM-DD`.
    pub release_date: Option<String>,
}

/// `[icon]`. Paths are as written, relative to the manifest's directory.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Icon {
    /// The app icon: a square PNG, at least 1024 by 1024.
    pub source: PathBuf,
    /// iOS dark appearance.
    pub dark: Option<PathBuf>,
    /// Monochrome variant: iOS tinted appearance and Android themed icon.
    pub tinted: Option<PathBuf>,
    /// Android adaptive background and Windows tile colour.
    pub background: Option<[u8; 3]>,
    /// Margin, in dp, between the 108 dp Android adaptive canvas and the art on each side.
    pub android_inset: u8,
    /// Scalable icon for Linux, copied as is.
    pub linux_svg: Option<PathBuf>,
    /// The app's own symbolic icons, each `<name>-symbolic.svg`, installed into hicolor so the
    /// icon theme finds them by name on Linux.
    pub symbols: Vec<PathBuf>,
}

/// The default Android inset: 21 dp per side keeps the art in the 66 dp safe zone.
pub const DEFAULT_ANDROID_INSET: u8 = 21;

/// A document type the app opens.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DocumentType {
    /// The name people see, such as "Notes Document".
    pub name: String,
    /// Lowercase ASCII identifier made from the name, unique in the manifest.
    pub slug: String,
    /// Extensions without the dot.
    pub extensions: Vec<String>,
    /// MIME type.
    pub mime: String,
    /// Whether the app edits or only views it.
    pub role: DocumentRole,
    /// The existing Uniform Type Identifier, when the type belongs to someone else. When `None`
    /// the app declares (exports) the type `<id>.<slug>`.
    pub uti: Option<String>,
}

/// What the app does with a document type.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DocumentRole {
    /// Opens and shows it.
    #[default]
    Viewer,
    /// Opens, changes and saves it.
    Editor,
}

/// App category, mapped to each platform's list.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs)]
pub enum Category {
    Business,
    DeveloperTools,
    Education,
    Finance,
    Games,
    GraphicsDesign,
    Medical,
    Music,
    Navigation,
    News,
    Photography,
    Productivity,
    SocialNetworking,
    Utilities,
    Video,
}

impl Category {
    /// `LSApplicationCategoryType`.
    pub fn apple(self) -> &'static str {
        match self {
            Self::Business => "public.app-category.business",
            Self::DeveloperTools => "public.app-category.developer-tools",
            Self::Education => "public.app-category.education",
            Self::Finance => "public.app-category.finance",
            Self::Games => "public.app-category.games",
            Self::GraphicsDesign => "public.app-category.graphics-design",
            Self::Medical => "public.app-category.medical",
            Self::Music => "public.app-category.music",
            Self::Navigation => "public.app-category.navigation",
            Self::News => "public.app-category.news",
            Self::Photography => "public.app-category.photography",
            Self::Productivity => "public.app-category.productivity",
            Self::SocialNetworking => "public.app-category.social-networking",
            Self::Utilities => "public.app-category.utilities",
            Self::Video => "public.app-category.video",
        }
    }

    /// Desktop entry `Categories`: a main category, then additional ones that require it.
    pub fn freedesktop(self) -> &'static [&'static str] {
        match self {
            Self::Business => &["Office"],
            Self::DeveloperTools => &["Development"],
            Self::Education => &["Education"],
            Self::Finance => &["Office", "Finance"],
            Self::Games => &["Game"],
            Self::GraphicsDesign => &["Graphics"],
            Self::Medical => &["Science", "MedicalSoftware"],
            Self::Music => &["AudioVideo", "Audio"],
            Self::Navigation => &["Utility", "Maps"],
            Self::News => &["Network", "News"],
            Self::Photography => &["Graphics", "Photography"],
            Self::Productivity => &["Office"],
            Self::SocialNetworking => &["Network", "Chat"],
            Self::Utilities => &["Utility"],
            Self::Video => &["AudioVideo", "Video"],
        }
    }

    /// Android `android:appCategory`, where Android has a match.
    pub fn android(self) -> Option<&'static str> {
        match self {
            Self::Games => Some("game"),
            Self::Music => Some("audio"),
            Self::Navigation => Some("maps"),
            Self::News => Some("news"),
            Self::Photography => Some("image"),
            Self::Business | Self::Productivity | Self::Finance => Some("productivity"),
            Self::SocialNetworking => Some("social"),
            Self::Video => Some("video"),
            _ => None,
        }
    }
}

/// `[permissions]`: why the app needs each, shown by the OS when it asks.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
#[allow(missing_docs)]
pub struct Permissions {
    pub camera: Option<String>,
    pub microphone: Option<String>,
    pub photos: Option<String>,
    pub location: Option<String>,
    pub contacts: Option<String>,
    pub calendars: Option<String>,
    pub bluetooth: Option<String>,
    pub local_network: Option<String>,
    pub notifications: Option<String>,
}

impl Permissions {
    /// Each permission's key and explanation, in a fixed order.
    pub fn entries(&self) -> [(&'static str, Option<&str>); 9] {
        [
            ("camera", self.camera.as_deref()),
            ("microphone", self.microphone.as_deref()),
            ("photos", self.photos.as_deref()),
            ("location", self.location.as_deref()),
            ("contacts", self.contacts.as_deref()),
            ("calendars", self.calendars.as_deref()),
            ("bluetooth", self.bluetooth.as_deref()),
            ("local_network", self.local_network.as_deref()),
            ("notifications", self.notifications.as_deref()),
        ]
    }
}

/// `[platforms.*]`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Platforms {
    /// `LSMinimumSystemVersion`.
    pub macos_minimum: String,
    /// `MinimumOSVersion`.
    pub ios_minimum: String,
    /// Android `minSdk`.
    pub android_min_sdk: u32,
    /// Android `applicationId`: the id with `-` as `_`, or the override.
    pub android_application_id: String,
    /// MSIX `Identity` publisher; `CN=<publisher>` when not set.
    pub msix_publisher: Option<String>,
}

/// Default `LSMinimumSystemVersion`.
pub const DEFAULT_MACOS_MINIMUM: &str = "26.0";
/// Default iOS `MinimumOSVersion`.
pub const DEFAULT_IOS_MINIMUM: &str = "26.0";
/// Default and lowest Android `minSdk`: the `pelage` library's.
pub const DEFAULT_ANDROID_MIN_SDK: u32 = 31;
/// Largest Android `versionCode` Play accepts.
pub const MAX_BUILD: u32 = 2_100_000_000;

// The serde side: every table denies unknown keys, so a typo fails with its line.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    app: RawApp,
    icon: RawIcon,
    #[serde(default)]
    urls: RawUrls,
    #[serde(default)]
    background: RawBackground,
    #[serde(default)]
    documents: Vec<RawDocument>,
    #[serde(default)]
    permissions: Permissions,
    #[serde(default)]
    platforms: RawPlatforms,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApp {
    name: String,
    id: String,
    version: Option<String>,
    build: Option<i64>,
    publisher: Option<String>,
    description: Option<String>,
    long_description: Option<String>,
    category: Option<Category>,
    copyright: Option<String>,
    accent: Option<String>,
    executable: Option<String>,
    license: Option<String>,
    homepage: Option<String>,
    release_date: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIcon {
    source: String,
    dark: Option<String>,
    tinted: Option<String>,
    background: Option<String>,
    android_inset: Option<i64>,
    linux_svg: Option<String>,
    #[serde(default)]
    symbols: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawUrls {
    #[serde(default)]
    schemes: Vec<String>,
    #[serde(default)]
    links: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackground {
    #[serde(default)]
    refresh: bool,
}

/// Most app links one manifest claims.
pub const MAX_APP_LINKS: usize = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDocument {
    name: String,
    extensions: Vec<String>,
    mime: String,
    #[serde(default)]
    role: DocumentRole,
    uti: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPlatforms {
    #[serde(default)]
    macos: RawApple,
    #[serde(default)]
    ios: RawApple,
    #[serde(default)]
    android: RawAndroid,
    #[serde(default)]
    windows: RawWindows,
    // Accepted so `[platforms.linux]` is a known table; it has no keys yet.
    #[serde(default)]
    #[expect(dead_code, reason = "parsed only to reject unknown keys")]
    linux: RawLinux,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApple {
    minimum: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroid {
    min_sdk: Option<i64>,
    application_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWindows {
    msix_publisher: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLinux {}

impl Manifest {
    /// Reads and validates the manifest at `path`.
    pub fn load(path: &Path, defaults: &Defaults) -> Result<Self> {
        let metadata =
            std::fs::metadata(path).map_err(|e| Error::io("read the manifest", path, e))?;
        if metadata.len() > 1024 * 1024 {
            return Err(Error::Parse {
                path: path.to_path_buf(),
                message: "the file is over 1 MiB; a NativeApp.toml is a few kilobytes".into(),
            });
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| Error::io("read the manifest", path, e))?;
        Self::parse(&text, path, defaults)
    }

    /// Parses and validates manifest text. `path` names the file in error messages.
    pub fn parse(text: &str, path: &Path, defaults: &Defaults) -> Result<Self> {
        let raw: RawManifest = toml::from_str(text).map_err(|e| Error::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        raw.validate(defaults)
    }
}

fn check(field: &str, result: std::result::Result<(), String>) -> Result<()> {
    result.map_err(|message| Error::invalid(field, message))
}

fn line(field: &str, value: &str) -> Result<()> {
    check(field, validate::single_line(value, validate::MAX_LINE_LEN))
}

fn optional_line(field: &str, value: &Option<String>) -> Result<()> {
    value.as_deref().map_or(Ok(()), |value| line(field, value))
}

fn relative_path(field: &str, value: &str) -> Result<PathBuf> {
    line(field, value)?;
    let path = PathBuf::from(value);
    if path.is_absolute()
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains(':')
    {
        return Err(Error::invalid(
            field,
            format!(
                "{value:?} is absolute; write a path relative to the directory of NativeApp.toml"
            ),
        ));
    }
    Ok(path)
}

impl RawManifest {
    fn validate(self, defaults: &Defaults) -> Result<Manifest> {
        let app = self.app.validate(defaults)?;
        let icon = self.icon.validate()?;

        let mut url_schemes: Vec<String> = Vec::new();
        for scheme in self.urls.schemes {
            check("[urls] schemes", validate::url_scheme(&scheme))?;
            if url_schemes.contains(&scheme) {
                return Err(Error::invalid(
                    "[urls] schemes",
                    format!("{scheme:?} is listed twice"),
                ));
            }
            url_schemes.push(scheme);
        }

        if self.urls.links.len() > MAX_APP_LINKS {
            return Err(Error::invalid(
                "[urls] links",
                format!("lists more than {MAX_APP_LINKS} links; claim a shorter path prefix"),
            ));
        }
        let mut app_links: Vec<AppLink> = Vec::new();
        for link in &self.urls.links {
            let (host, path) = validate::app_link(link)
                .map_err(|message| Error::invalid("[urls] links", message))?;
            let link_value = AppLink { host, path };
            if app_links.contains(&link_value) {
                return Err(Error::invalid(
                    "[urls] links",
                    format!("{link:?} is listed twice"),
                ));
            }
            app_links.push(link_value);
        }

        let mut documents: Vec<DocumentType> = Vec::new();
        for (index, document) in self.documents.into_iter().enumerate() {
            let field = |key: &str| format!("[[documents]] #{} {key}", index + 1);
            line(&field("name"), &document.name)?;
            check(&field("mime"), validate::mime(&document.mime))?;
            if document.extensions.is_empty() {
                return Err(Error::invalid(
                    field("extensions"),
                    "list at least one extension, such as [\"notes\"]",
                ));
            }
            for extension in &document.extensions {
                check(&field("extensions"), validate::extension(extension))?;
            }
            if let Some(uti) = &document.uti {
                let ok = uti.split('.').count() >= 2
                    && uti.len() <= 255
                    && uti.split('.').all(|part| !part.is_empty())
                    && uti
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'));
                if !ok {
                    return Err(Error::invalid(
                        field("uti"),
                        format!(
                            "{uti:?} is not a Uniform Type Identifier such as \"public.plain-text\""
                        ),
                    ));
                }
            }
            let slug = validate::slug(&document.name, &format!("document{}", index + 1));
            if documents.iter().any(|d| d.slug == slug) {
                return Err(Error::invalid(
                    field("name"),
                    format!(
                        "{:?} gives the identifier {slug:?}, which an earlier document type has; rename one",
                        document.name
                    ),
                ));
            }
            for extension in &document.extensions {
                if documents.iter().any(|d| d.extensions.contains(extension)) {
                    return Err(Error::invalid(
                        field("extensions"),
                        format!("{extension:?} belongs to an earlier document type already"),
                    ));
                }
            }
            documents.push(DocumentType {
                name: document.name,
                slug,
                extensions: document.extensions,
                mime: document.mime,
                role: document.role,
                uti: document.uti,
            });
        }

        for (key, text) in self.permissions.entries() {
            if let Some(text) = text {
                line(&format!("[permissions] {key}"), text)?;
            }
        }

        let platforms = self.platforms.validate(&app.id)?;
        Ok(Manifest {
            app,
            icon,
            url_schemes,
            app_links,
            background: Background {
                refresh: self.background.refresh,
            },
            documents,
            permissions: self.permissions,
            platforms,
        })
    }
}

impl RawApp {
    fn validate(self, defaults: &Defaults) -> Result<App> {
        line("[app] name", &self.name)?;
        if self.name.len() > 255 {
            return Err(Error::invalid(
                "[app] name",
                "is over 255 bytes; use a short name",
            ));
        }
        check("[app] id", validate::app_id(&self.id))?;

        let (version_text, version_field) = match (self.version, &defaults.version) {
            (Some(version), _) => (version, "[app] version"),
            (None, Some(version)) => (version.clone(), "[app] version (from Cargo.toml)"),
            (None, None) => {
                return Err(Error::invalid(
                    "[app] version",
                    "is missing; set it, such as version = \"1.0.0\", or run from a crate whose Cargo.toml has one",
                ));
            }
        };
        let version =
            validate::version(&version_text).map_err(|m| Error::invalid(version_field, m))?;

        let build = match self.build {
            None => 1,
            Some(build) => u32::try_from(build)
                .ok()
                .filter(|build| (1..=MAX_BUILD).contains(build))
                .ok_or_else(|| {
                    Error::invalid("[app] build", format!("{build} must be between 1 and {MAX_BUILD} (Android's versionCode limit)"))
                })?,
        };

        optional_line("[app] publisher", &self.publisher)?;
        optional_line("[app] description", &self.description)?;
        let long_description = match &self.long_description {
            Some(text) => validate::paragraphs(text, validate::MAX_LONG_TEXT_LEN)
                .map_err(|m| Error::invalid("[app] long_description", m))?,
            None => Vec::new(),
        };
        optional_line("[app] copyright", &self.copyright)?;
        let accent = self
            .accent
            .as_deref()
            .map(validate::color)
            .transpose()
            .map_err(|m| Error::invalid("[app] accent", m))?;

        let (executable, executable_field) = match (self.executable, &defaults.executable) {
            (Some(executable), _) => (executable, "[app] executable"),
            (None, Some(executable)) => (
                executable.clone(),
                "[app] executable (from Cargo.toml's package name)",
            ),
            (None, None) => {
                let last = self
                    .id
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                (last, "[app] executable (from the last segment of [app] id)")
            }
        };
        check(executable_field, validate::executable(&executable))?;

        if let Some(license) = &self.license {
            check("[app] license", validate::license(license))?;
        }
        if let Some(homepage) = &self.homepage {
            check("[app] homepage", validate::https_url(homepage))?;
        }
        if let Some(date) = &self.release_date {
            check("[app] release_date", validate::date(date))?;
        }

        Ok(App {
            name: self.name,
            id: self.id,
            version,
            build,
            publisher: self.publisher,
            description: self.description,
            long_description,
            category: self.category,
            copyright: self.copyright,
            accent,
            executable,
            license: self.license,
            homepage: self.homepage,
            release_date: self.release_date,
        })
    }
}

impl RawIcon {
    fn validate(self) -> Result<Icon> {
        let source = relative_path("[icon] source", &self.source)?;
        let dark = self
            .dark
            .as_deref()
            .map(|p| relative_path("[icon] dark", p))
            .transpose()?;
        let tinted = self
            .tinted
            .as_deref()
            .map(|p| relative_path("[icon] tinted", p))
            .transpose()?;
        let linux_svg = self
            .linux_svg
            .as_deref()
            .map(|p| relative_path("[icon] linux_svg", p))
            .transpose()?;
        if let Some(svg) = &linux_svg
            && svg
                .extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case("svg"))
        {
            return Err(Error::invalid("[icon] linux_svg", "must name an .svg file"));
        }
        let mut symbols: Vec<PathBuf> = Vec::new();
        for value in &self.symbols {
            let path = relative_path("[icon] symbols", value)?;
            let name = symbol_name(&path)
                .map_err(|why| Error::invalid("[icon] symbols", format!("{value:?} {why}")))?;
            if symbols.iter().any(|p| symbol_name(p).ok() == Some(name)) {
                return Err(Error::invalid(
                    "[icon] symbols",
                    format!("{name} is listed twice"),
                ));
            }
            symbols.push(path);
        }
        let background = self
            .background
            .as_deref()
            .map(validate::color)
            .transpose()
            .map_err(|m| Error::invalid("[icon] background", m))?;
        let android_inset = match self.android_inset {
            None => DEFAULT_ANDROID_INSET,
            Some(inset) => u8::try_from(inset).ok().filter(|inset| *inset <= 36).ok_or_else(|| {
                Error::invalid(
                    "[icon] android_inset",
                    format!("{inset} must be 0 to 36 dp; 21 keeps the art inside the 66 dp safe zone"),
                )
            })?,
        };
        Ok(Icon {
            source,
            dark,
            tinted,
            background,
            android_inset,
            linux_svg,
            symbols,
        })
    }
}

/// The icon name a symbol file installs as: its file stem, which must end in `-symbolic` and
/// hold only ASCII letters, digits, `-`, `_` and `.`.
pub fn symbol_name(path: &Path) -> std::result::Result<&str, &'static str> {
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("svg"))
    {
        return Err("must name an .svg file");
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("must have a UTF-8 file name")?;
    if !stem.ends_with("-symbolic") || stem == "-symbolic" {
        return Err("must be named <icon>-symbolic.svg, as freedesktop symbolic icons are");
    }
    if !stem
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || stem.starts_with('.')
    {
        return Err("must be named with ASCII letters, digits, '-', '_' and '.'");
    }
    Ok(stem)
}

impl RawPlatforms {
    fn validate(self, id: &str) -> Result<Platforms> {
        let macos_minimum = self
            .macos
            .minimum
            .unwrap_or_else(|| DEFAULT_MACOS_MINIMUM.into());
        check(
            "[platforms.macos] minimum",
            validate::os_version(&macos_minimum),
        )?;
        let ios_minimum = self
            .ios
            .minimum
            .unwrap_or_else(|| DEFAULT_IOS_MINIMUM.into());
        check(
            "[platforms.ios] minimum",
            validate::os_version(&ios_minimum),
        )?;

        let android_min_sdk = match self.android.min_sdk {
            None => DEFAULT_ANDROID_MIN_SDK,
            Some(sdk) => u32::try_from(sdk)
                .ok()
                .filter(|sdk| (DEFAULT_ANDROID_MIN_SDK..=99).contains(sdk))
                .ok_or_else(|| {
                    Error::invalid(
                        "[platforms.android] min_sdk",
                        format!("{sdk} must be {DEFAULT_ANDROID_MIN_SDK} or higher; the pelage library needs API {DEFAULT_ANDROID_MIN_SDK}"),
                    )
                })?,
        };
        let android_application_id = match self.android.application_id {
            Some(application_id) => {
                check(
                    "[platforms.android] application_id",
                    validate::android_id(&application_id),
                )?;
                application_id
            }
            None => validate::android_id_from(id)
                .map_err(|m| Error::invalid("[app] id (for Android)", m))?,
        };
        if let Some(publisher) = &self.windows.msix_publisher {
            check(
                "[platforms.windows] msix_publisher",
                validate::msix_publisher(publisher),
            )?;
        }
        Ok(Platforms {
            macos_minimum,
            ios_minimum,
            android_min_sdk,
            android_application_id,
            msix_publisher: self.windows.msix_publisher,
        })
    }
}

#[cfg(test)]
mod tests;
