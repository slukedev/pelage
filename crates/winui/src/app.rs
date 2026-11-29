//! Minimal `Microsoft.UI.Xaml.Application` subclass for island hosting.
//!
//! XAML resolves types through the application's `IXamlMetadataProvider` and
//! looks up control templates through `Application.Resources`, so a host
//! without a XAML compiler forwards the former to
//! `XamlControlsXamlMetaDataProvider` and merges `XamlControlsResources` into
//! the latter.

use crate::bindings::{
    Application, IXamlMetadataProvider, IXamlMetadataProvider_Impl, IXamlType, ResourceDictionary,
    TypeName, XamlControlsResources, XamlControlsXamlMetaDataProvider, XmlnsDefinition,
};
use crate::bootstrap::step;
use std::cell::RefCell;
use windows_core::{Array, HSTRING, Interface, Result, implement};

#[implement(IXamlMetadataProvider)]
struct HostApplication {
    provider: RefCell<Option<XamlControlsXamlMetaDataProvider>>,
}

impl HostApplication_Impl {
    fn provider(&self) -> Result<XamlControlsXamlMetaDataProvider> {
        if let Some(provider) = self.provider.borrow().as_ref() {
            return Ok(provider.clone());
        }
        let provider = XamlControlsXamlMetaDataProvider::new()?;
        *self.provider.borrow_mut() = Some(provider.clone());
        Ok(provider)
    }
}

impl IXamlMetadataProvider_Impl for HostApplication_Impl {
    fn GetXamlType(&self, r#type: &TypeName) -> Result<IXamlType> {
        self.provider()?.GetXamlType(r#type)
    }

    fn GetXamlTypeByFullName(&self, full_name: &HSTRING) -> Result<IXamlType> {
        self.provider()?
            .GetXamlTypeByFullName(&full_name.to_string_lossy())
    }

    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.provider()?.GetXmlnsDefinitions()
    }
}

/// Creates the composed application object.
pub(crate) fn create() -> crate::Result<Application> {
    Application::compose(HostApplication {
        provider: RefCell::new(None),
    })
    .map_err(step("Application"))
}

/// Merges the Fluent control resources into the application. XAML objects need the thread's
/// XAML core, so this runs after `WindowsXamlManager` started it.
pub(crate) fn merge_controls(application: &Application) -> crate::Result<()> {
    let merge = || -> Result<()> {
        let controls: ResourceDictionary = XamlControlsResources::new()?.cast()?;
        application
            .Resources()?
            .MergedDictionaries()?
            .Append(&controls)
    };
    merge().map_err(step("XamlControlsResources"))
}
