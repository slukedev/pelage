#[cfg(target_os = "macos")]
pub(crate) mod macos;

#[cfg(target_os = "macos")]
pub(crate) use macos::controls::menu::MenuViewBuild;
#[cfg(not(target_os = "macos"))]
pub(crate) type MenuViewBuild = ();
