use std::any::Any;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, GlobalElementId, Img, Pixels, RenderImage, Size, Styled, Window, img};

pub fn element_key(id: Option<&GlobalElementId>) -> u64 {
    hash_of(id.expect("native components always return an ElementId"))
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Layer {
    Above,
    /// Beneath GPUI's view: GPUI paints over it and it never receives input.
    Below,
}

/// A system font's design. `Rounded` is SF Pro Rounded on macOS and iOS, through the font
/// descriptor's rounded design. Windows, Linux and Android ship no rounded system face, so there
/// the system font stays.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum FontDesign {
    #[default]
    Default,
    Rounded,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum ControlSize {
    Mini,
    Small,
    #[default]
    Regular,
    Large,
    ExtraLarge,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum CheckState {
    Off,
    On,
    Mixed,
}

impl CheckState {
    /// `-1` mixed, `0` off, anything else on: AppKit's control state values.
    pub(crate) fn from_native(raw: i64) -> Self {
        match raw {
            -1 => Self::Mixed,
            0 => Self::Off,
            _ => Self::On,
        }
    }
}

impl From<bool> for CheckState {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

/// A rendered icon or symbol at a size and display scale.
#[derive(Clone)]
pub struct Symbol {
    pub image: Arc<RenderImage>,
    pub size: Size<Pixels>,
    pub scale: f32,
}

impl Symbol {
    pub fn img(&self) -> Img {
        img(self.image.clone())
            .w(self.size.width)
            .h(self.size.height)
    }
}

/// A file, folder or type whose system icon is wanted.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum FileType<'a> {
    Folder,
    FullFolder,
    /// A filename extension without the dot, e.g. `"zip"`.
    Extension(&'a str),
    Uti(&'a str),
    Path(&'a str),
    FullPath(&'a str),
    /// An AppKit image by name, e.g. `"NSTrashFull"`.
    Named(&'a str),
}

impl FileType<'_> {
    pub(crate) fn tag(self) -> String {
        match self {
            FileType::Folder => "uti:public.folder".into(),
            FileType::FullFolder => "uti:public.folder+full".into(),
            FileType::Uti(uti) => format!("uti:{uti}"),
            FileType::Extension(extension) => format!("ext:{extension}"),
            FileType::Path(path) => format!("path:{path}"),
            FileType::FullPath(path) => format!("path:{path}+full"),
            FileType::Named(name) => format!("named:{name}"),
        }
    }

    #[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
    pub(crate) fn from_tag(tag: &str) -> Option<FileType<'_>> {
        let (scheme, value) = tag.split_once(':')?;
        Some(match scheme {
            "uti" => match value {
                "public.folder" => FileType::Folder,
                "public.folder+full" => FileType::FullFolder,
                uti => FileType::Uti(uti),
            },
            "ext" => FileType::Extension(value),
            "path" => match value.strip_suffix("+full") {
                Some(path) => FileType::FullPath(path),
                None => FileType::Path(value),
            },
            "named" => FileType::Named(value),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NativeValue {
    None,
    Bool(bool),
    Number(f64),
    Int(i64),
    Text(String),
}

/// `Int` is `integerValue`, which on a pop-up is the cell state rather than the selection.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ValueKind {
    None,
    Bool,
    Number,
    Int,
    Text,
}

pub type NativeHandler = Rc<dyn Fn(NativeValue, &mut Window, &mut App)>;
pub type NativeDispatch = Rc<dyn Fn(Box<dyn Any>, &mut Window, &mut App)>;

pub(crate) fn bool_handler(
    handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> NativeHandler {
    Rc::new(move |value, window, cx| {
        if let NativeValue::Bool(on) = value {
            handler(&on, window, cx);
        }
    })
}

pub(crate) fn number_handler(
    handler: impl Fn(&f64, &mut Window, &mut App) + 'static,
) -> NativeHandler {
    Rc::new(move |value, window, cx| {
        if let NativeValue::Number(number) = value {
            handler(&number, window, cx);
        }
    })
}

pub(crate) fn text_handler(
    handler: impl Fn(&String, &mut Window, &mut App) + 'static,
) -> NativeHandler {
    Rc::new(move |value, window, cx| {
        if let NativeValue::Text(text) = value {
            handler(&text, window, cx);
        }
    })
}

pub(crate) fn hash_of(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
