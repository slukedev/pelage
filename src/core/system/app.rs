//! Who the app is and what it runs on.

use std::path::Path;
use std::sync::OnceLock;

use super::{SystemError, TextRules, check_line};

/// The longest app id, in bytes: Apple's limit for a bundle identifier.
pub const APP_ID_MAX_BYTES: usize = 155;
/// The longest app name, in characters.
pub const APP_NAME_MAX_CHARS: usize = 128;
const VERSION_MAX_BYTES: usize = 64;

/// The app's identity: a reverse-DNS id (`com.example.notes`), the name people see, and its
/// version. Make one with [`app_info!`](crate::app_info), which reads the crate's package
/// metadata, or [`AppInfo::new`], change any field, and pass it to
/// [`configure`](crate::system::configure) at launch.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppInfo {
    /// Reverse-DNS: ASCII letters, digits and `-` in at least two `.`-separated parts, at most
    /// 155 bytes.
    pub id: String,
    /// What people see: not blank, no control characters, at most 128 characters.
    pub name: String,
    /// The marketing version, such as `1.4.0`.
    pub version: String,
    /// The build number, such as `412`, where the platform keeps one apart from the version.
    pub build: Option<String>,
}

impl AppInfo {
    pub fn new(id: impl Into<String>, name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            build: None,
        }
    }

    pub fn build(mut self, build: impl Into<String>) -> Self {
        self.build = Some(build.into());
        self
    }

    /// What [`app_info!`](crate::app_info) expands to: the values set at build time where they
    /// are set and not empty, else the package's own. With no id set, the id is
    /// [`fallback_app_id`] of the package name.
    #[doc(hidden)]
    pub fn from_build(
        package_name: &str,
        package_version: &str,
        id: Option<&str>,
        name: Option<&str>,
        version: Option<&str>,
        build: Option<&str>,
    ) -> Self {
        fn set(value: Option<&str>) -> Option<&str> {
            value.filter(|value| !value.trim().is_empty())
        }
        Self {
            id: set(id).map_or_else(|| fallback_app_id(package_name), str::to_owned),
            name: set(name).unwrap_or(package_name).to_owned(),
            version: set(version).unwrap_or(package_version).to_owned(),
            build: set(build).map(str::to_owned),
        }
    }

    /// Checks every field against the rules on [`AppInfo`].
    pub fn validate(&self) -> Result<(), SystemError> {
        validate_app_id(&self.id)?;
        validate_app_name(&self.name)?;
        check_line(&self.version, VERSION_MAX_BYTES, true, VERSION)?;
        if let Some(build) = &self.build {
            check_line(build, VERSION_MAX_BYTES, true, BUILD)?;
        }
        Ok(())
    }
}

const VERSION: TextRules = TextRules {
    blank: "the app version is empty",
    too_long: "the app version is longer than 64 bytes",
    control: "the app version holds a control character",
};

const BUILD: TextRules = TextRules {
    blank: "the app build is empty",
    too_long: "the app build is longer than 64 bytes",
    control: "the app build holds a control character",
};

/// A reverse-DNS id: ASCII letters, digits and `-` in at least two non-empty `.`-separated
/// parts, at most [`APP_ID_MAX_BYTES`]. The same rule names a
/// [`SecureStore`](crate::system::SecureStore)'s service.
pub fn validate_app_id(id: &str) -> Result<(), SystemError> {
    if id.is_empty() {
        return Err(SystemError::InvalidInput("the app id is empty"));
    }
    if id.len() > APP_ID_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "the app id is longer than 155 bytes",
        ));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return Err(SystemError::InvalidInput(
            "the app id may hold only ASCII letters, digits, '-' and '.'",
        ));
    }
    if id.split('.').any(str::is_empty) {
        return Err(SystemError::InvalidInput(
            "the app id has an empty part between dots",
        ));
    }
    if !id.contains('.') {
        return Err(SystemError::InvalidInput(
            "the app id needs at least two parts, as in com.example.app",
        ));
    }
    Ok(())
}

/// Not blank, no control characters, at most [`APP_NAME_MAX_CHARS`] characters.
pub fn validate_app_name(name: &str) -> Result<(), SystemError> {
    if name.trim().is_empty() {
        return Err(SystemError::InvalidInput("the app name is empty"));
    }
    if name.chars().count() > APP_NAME_MAX_CHARS {
        return Err(SystemError::InvalidInput(
            "the app name is longer than 128 characters",
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(SystemError::InvalidInput(
            "the app name holds a control character",
        ));
    }
    Ok(())
}

/// A valid id made from a package or executable name: `app.` and the name lowercased, with every
/// run of other characters turned into one `-`. `My_Tool 2` becomes `app.my-tool-2`; a name with
/// nothing usable becomes `app.app`.
pub fn fallback_app_id(name: &str) -> String {
    let mut part = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            part.push(c.to_ascii_lowercase());
        } else if !part.is_empty() && !part.ends_with('-') {
            part.push('-');
        }
    }
    let room = APP_ID_MAX_BYTES - "app.".len();
    part.truncate(room);
    let part = part.trim_end_matches('-');
    if part.is_empty() {
        "app.app".to_owned()
    } else {
        format!("app.{part}")
    }
}

/// An id the OS reports (a bundle identifier, an Android package name) in this crate's rules:
/// `_`, which Android allows, becomes `-`. `None` when it is still not a valid id.
pub fn normalize_os_app_id(raw: &str) -> Option<String> {
    let id = raw.trim().replace('_', "-");
    validate_app_id(&id).ok().map(|()| id)
}

/// The identity of an app nobody configured and the OS cannot name: its executable's file stem
/// as the name, [`fallback_app_id`] of that as the id, and version `0.0.0`.
pub fn app_info_from_exe(exe: Option<&Path>) -> AppInfo {
    let stem = exe
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str())
        .filter(|stem| validate_app_name(stem).is_ok())
        .unwrap_or("app");
    AppInfo::new(fallback_app_id(stem), stem, "0.0.0")
}

/// Holds the [`AppInfo`] the app configured, once.
#[derive(Debug, Default)]
pub struct AppInfoStore(OnceLock<AppInfo>);

impl AppInfoStore {
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Stores `info` after validating it. Configuring the same info again is fine; different
    /// info after the first is refused.
    pub fn configure(&self, info: AppInfo) -> Result<(), SystemError> {
        info.validate()?;
        match self.0.set(info) {
            Ok(()) => Ok(()),
            Err(info) if self.0.get() == Some(&info) => Ok(()),
            Err(_) => Err(SystemError::InvalidInput(
                "the app info is already configured with other values",
            )),
        }
    }

    pub fn get(&self) -> Option<&AppInfo> {
        self.0.get()
    }

    /// The configured info, else the OS's (when it is valid), else [`app_info_from_exe`].
    pub fn resolve(
        &self,
        os: impl FnOnce() -> Option<AppInfo>,
        exe: impl FnOnce() -> Option<std::path::PathBuf>,
    ) -> AppInfo {
        if let Some(info) = self.get() {
            return info.clone();
        }
        if let Some(info) = os().filter(|info| info.validate().is_ok()) {
            return info;
        }
        app_info_from_exe(exe().as_deref())
    }
}

/// The operating system the app runs on.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Os {
    MacOs,
    Ios,
    Windows,
    Linux,
    Android,
}

impl Os {
    /// The OS this build targets.
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "ios")]
        {
            Self::Ios
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
    }
}

/// The kind of device the app runs on.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum DeviceKind {
    Desktop,
    Phone,
    Tablet,
}

/// What the app runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SystemInfo {
    pub os: Os,
    /// The OS's own version string, such as `26.1` or `10.0.26100`; empty when unknown.
    pub os_version: String,
    pub device: DeviceKind,
    /// The user's language as a BCP 47 tag, such as `en-US`; `und` when unknown.
    pub locale: String,
    /// The name the user gave this device, as the system shows it ("Luke's MacBook Pro"), to
    /// tell their devices apart; `None` when the system has none to give. iOS 16 and later
    /// answer only the model ("iPhone") unless the app has Apple's user-assigned device name
    /// entitlement.
    pub device_name: Option<String>,
}

const OS_VERSION_MAX_BYTES: usize = 64;
const DEVICE_NAME_MAX_BYTES: usize = 128;

impl SystemInfo {
    /// What is known without asking the OS: the target's OS, the usual device for it, no
    /// version and an unknown locale.
    pub fn unknown() -> Self {
        let os = Os::current();
        Self {
            os,
            os_version: String::new(),
            device: match os {
                Os::Ios | Os::Android => DeviceKind::Phone,
                _ => DeviceKind::Desktop,
            },
            locale: "und".to_owned(),
            device_name: None,
        }
    }

    /// The same info with what the OS reported made safe to show: control characters dropped
    /// from the version and the device name, which are cut to 64 and 128 bytes, a blank name
    /// `None`, and the locale through [`normalize_locale`].
    pub(crate) fn sanitized(self) -> Self {
        let device_name = self
            .device_name
            .as_deref()
            .map(|name| shown(name, DEVICE_NAME_MAX_BYTES))
            .filter(|name| !name.is_empty());
        Self {
            os_version: shown(&self.os_version, OS_VERSION_MAX_BYTES),
            locale: normalize_locale(&self.locale),
            device_name,
            ..self
        }
    }
}

/// `text` trimmed, without control characters, and cut to `max_bytes` on a character boundary.
fn shown(text: &str, max_bytes: usize) -> String {
    let mut text: String = text.chars().filter(|c| !c.is_control()).collect();
    truncate_at_char(&mut text, max_bytes);
    text.trim().to_owned()
}

fn truncate_at_char(text: &mut String, max_bytes: usize) {
    if text.len() > max_bytes {
        let mut end = max_bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
}

/// A locale as a BCP 47 tag: POSIX's `en_US.UTF-8` and `sr_RS@latin` become `en-US` and
/// `sr-RS`; `C`, `POSIX`, empty and malformed values become `und`.
pub fn normalize_locale(raw: &str) -> String {
    let base = raw
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    let well_formed = !base.is_empty()
        && base.len() <= 35
        && base.split('-').all(|part| {
            (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        && base
            .split('-')
            .next()
            .is_some_and(|language| language.bytes().all(|b| b.is_ascii_alphabetic()));
    if !well_formed || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return "und".to_owned();
    }
    base
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn info() -> AppInfo {
        AppInfo::new("com.example.notes", "Notes", "1.2.0")
    }

    #[test]
    fn a_reverse_dns_id_is_valid() {
        for id in ["com.example.notes", "a.b", "org.my-company.App2", "x.y.z.w"] {
            assert_eq!(validate_app_id(id), Ok(()), "{id}");
        }
    }

    #[test]
    fn an_empty_id_is_rejected() {
        assert_eq!(
            validate_app_id(""),
            Err(SystemError::InvalidInput("the app id is empty"))
        );
    }

    #[test]
    fn an_id_with_one_part_is_rejected() {
        assert_eq!(
            validate_app_id("notes"),
            Err(SystemError::InvalidInput(
                "the app id needs at least two parts, as in com.example.app"
            ))
        );
    }

    #[test]
    fn an_id_with_an_empty_part_is_rejected() {
        for id in [".com.example", "com.example.", "com..example", "."] {
            assert_eq!(
                validate_app_id(id),
                Err(SystemError::InvalidInput(
                    "the app id has an empty part between dots"
                )),
                "{id}"
            );
        }
    }

    #[test]
    fn an_id_at_the_length_limit_is_valid_and_one_more_byte_is_not() {
        let at_limit = format!("a.{}", "b".repeat(APP_ID_MAX_BYTES - 2));
        assert_eq!(validate_app_id(&at_limit), Ok(()));
        assert_eq!(
            validate_app_id(&format!("{at_limit}c")),
            Err(SystemError::InvalidInput(
                "the app id is longer than 155 bytes"
            ))
        );
    }

    #[test]
    fn an_id_accepts_exactly_letters_digits_dash_and_dot() {
        for b in 0u8..=127 {
            let id = format!("com.a{}b", b as char);
            let allowed = b.is_ascii_alphanumeric() || b == b'-' || b == b'.';
            assert_eq!(validate_app_id(&id).is_ok(), allowed, "byte {b}");
        }
    }

    #[test]
    fn an_id_rejects_unicode_nul_and_path_characters() {
        for id in [
            "com.exämple.app",
            "com.example\0.app",
            "com/example.app",
            "com\\example.app",
            "com.example.app ",
            "com.ex_ample.app",
        ] {
            assert!(validate_app_id(id).is_err(), "{id:?}");
        }
    }

    #[test]
    fn a_name_is_valid_up_to_128_characters() {
        assert_eq!(validate_app_name(&"é".repeat(128)), Ok(()));
        assert_eq!(
            validate_app_name(&"é".repeat(129)),
            Err(SystemError::InvalidInput(
                "the app name is longer than 128 characters"
            ))
        );
    }

    #[test]
    fn a_blank_name_is_rejected() {
        for name in ["", "   ", "\u{3000}"] {
            assert_eq!(
                validate_app_name(name),
                Err(SystemError::InvalidInput("the app name is empty")),
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_name_with_a_control_character_is_rejected() {
        for name in ["No\0tes", "Notes\n", "Notes\u{1b}[31m"] {
            assert_eq!(
                validate_app_name(name),
                Err(SystemError::InvalidInput(
                    "the app name holds a control character"
                )),
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_unicode_name_is_valid() {
        assert_eq!(validate_app_name("ノート 📝"), Ok(()));
    }

    #[test]
    fn app_info_validates_version_and_build() {
        assert_eq!(info().validate(), Ok(()));
        assert_eq!(info().build("412").validate(), Ok(()));
        let mut blank_version = info();
        blank_version.version = " ".into();
        assert_eq!(
            blank_version.validate(),
            Err(SystemError::InvalidInput("the app version is empty"))
        );
        assert_eq!(
            info().build("4\n12").validate(),
            Err(SystemError::InvalidInput(
                "the app build holds a control character"
            ))
        );
    }

    #[test]
    fn fallback_ids_are_lowercase_and_dashed() {
        assert_eq!(fallback_app_id("pelage"), "app.pelage");
        assert_eq!(fallback_app_id("My_Tool 2"), "app.my-tool-2");
        assert_eq!(fallback_app_id("__weird__"), "app.weird");
        assert_eq!(fallback_app_id("日本"), "app.app");
        assert_eq!(fallback_app_id(""), "app.app");
    }

    #[test]
    fn a_fallback_id_is_always_valid() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let alphabet: Vec<char> = "aZ09-_. é日\0\n/\\".chars().collect();
        for len in 0..400 {
            let name: String = (0..len % 200)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    alphabet[(seed % alphabet.len() as u64) as usize]
                })
                .collect();
            let id = fallback_app_id(&name);
            assert_eq!(validate_app_id(&id), Ok(()), "{name:?} -> {id:?}");
        }
        assert_eq!(validate_app_id(&fallback_app_id(&"a".repeat(1000))), Ok(()));
    }

    #[test]
    fn from_build_prefers_values_set_at_build_time() {
        let info = AppInfo::from_build(
            "notes",
            "1.0.0",
            Some("com.example.notes"),
            Some("Notes"),
            Some("1.2.0"),
            Some("7"),
        );
        assert_eq!(
            info,
            AppInfo::new("com.example.notes", "Notes", "1.2.0").build("7")
        );
    }

    #[test]
    fn from_build_falls_back_to_the_package() {
        let info = AppInfo::from_build("my-notes", "0.3.1", None, Some(""), Some(""), Some(" "));
        assert_eq!(info, AppInfo::new("app.my-notes", "my-notes", "0.3.1"));
        assert_eq!(info.validate(), Ok(()));
    }

    #[test]
    fn os_ids_turn_underscores_into_dashes() {
        assert_eq!(
            normalize_os_app_id("com.example.my_app"),
            Some("com.example.my-app".into())
        );
        assert_eq!(normalize_os_app_id("single"), None);
        assert_eq!(normalize_os_app_id(""), None);
    }

    #[test]
    fn exe_info_uses_the_file_stem() {
        let info = app_info_from_exe(Some(Path::new("/usr/bin/My Tool.exe")));
        assert_eq!(info, AppInfo::new("app.my-tool", "My Tool", "0.0.0"));
        assert_eq!(info.validate(), Ok(()));
    }

    #[test]
    fn exe_info_without_a_usable_stem_is_app() {
        assert_eq!(
            app_info_from_exe(None),
            AppInfo::new("app.app", "app", "0.0.0")
        );
        assert_eq!(app_info_from_exe(Some(Path::new("/"))).name, "app");
    }

    #[test]
    fn configuring_once_stores_the_info() {
        let store = AppInfoStore::new();
        assert_eq!(store.configure(info()), Ok(()));
        assert_eq!(store.get(), Some(&info()));
    }

    #[test]
    fn configuring_the_same_info_twice_is_fine() {
        let store = AppInfoStore::new();
        store.configure(info()).unwrap();
        assert_eq!(store.configure(info()), Ok(()));
    }

    #[test]
    fn configuring_different_info_twice_is_refused() {
        let store = AppInfoStore::new();
        store.configure(info()).unwrap();
        assert_eq!(
            store.configure(info().build("2")),
            Err(SystemError::InvalidInput(
                "the app info is already configured with other values"
            ))
        );
        assert_eq!(store.get(), Some(&info()));
    }

    #[test]
    fn configuring_invalid_info_stores_nothing() {
        let store = AppInfoStore::new();
        assert!(store.configure(AppInfo::new("bad", "Notes", "1")).is_err());
        assert_eq!(store.get(), None);
        assert_eq!(store.configure(info()), Ok(()));
    }

    #[test]
    fn resolve_prefers_configured_then_os_then_exe() {
        let store = AppInfoStore::new();
        let os = AppInfo::new("com.example.os", "OS", "2");
        let exe = || Some(PathBuf::from("/bin/tool"));
        assert_eq!(store.resolve(|| Some(os.clone()), exe), os);
        assert_eq!(
            store.resolve(|| Some(AppInfo::new("bad", "x", "1")), exe),
            AppInfo::new("app.tool", "tool", "0.0.0")
        );
        store.configure(info()).unwrap();
        assert_eq!(store.resolve(|| Some(os.clone()), exe), info());
    }

    #[test]
    fn locales_become_bcp47_tags() {
        assert_eq!(normalize_locale("en_US.UTF-8"), "en-US");
        assert_eq!(normalize_locale("sr_RS@latin"), "sr-RS");
        assert_eq!(normalize_locale("zh-Hant-TW"), "zh-Hant-TW");
        assert_eq!(normalize_locale(" de "), "de");
    }

    #[test]
    fn unknown_locales_become_und() {
        for raw in [
            "", "C", "POSIX", "c.UTF-8", "en_US\0", "-US", "e n", "12-US",
        ] {
            assert_eq!(normalize_locale(raw), "und", "{raw:?}");
        }
        assert_eq!(normalize_locale(&"a".repeat(36)), "und");
    }

    #[test]
    fn sanitized_system_info_drops_controls_and_caps_the_version() {
        let info = SystemInfo {
            os_version: format!(" 26.1\u{1b}[0m{}", "é".repeat(40)),
            locale: "fr_FR.UTF-8".into(),
            ..SystemInfo::unknown()
        }
        .sanitized();
        assert!(!info.os_version.chars().any(char::is_control));
        assert!(info.os_version.len() <= 64);
        assert!(info.os_version.starts_with("26.1[0m"));
        assert_eq!(info.locale, "fr-FR");
    }

    #[test]
    fn sanitized_device_names_are_one_short_line_or_none() {
        let named = |name: &str| {
            SystemInfo {
                device_name: Some(name.to_owned()),
                ..SystemInfo::unknown()
            }
            .sanitized()
            .device_name
        };
        assert_eq!(
            named("  Luke\u{2019}s MacBook Pro\n"),
            Some("Luke\u{2019}s MacBook Pro".into())
        );
        assert_eq!(named("Pixel\u{0}\u{1b}9"), Some("Pixel9".into()));
        assert_eq!(named(" \t "), None);
        let long = named(&"\u{e9}".repeat(100)).unwrap();
        assert_eq!(long.len(), 128);
        assert!(long.chars().all(|c| c == '\u{e9}'));
    }

    #[test]
    fn unknown_system_info_is_already_clean() {
        let info = SystemInfo::unknown();
        assert_eq!(info.clone().sanitized(), info);
        assert_eq!(info.locale, "und");
        assert!(info.os_version.is_empty());
    }
}
