//! Accessible names. A form row offers its title to the first control inside it, which takes it
//! unless it has a name of its own: a screen reader says "Wi-Fi, switch, on", not "switch, on".

use std::cell::RefCell;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Window,
};

thread_local! {
    static OFFERED: RefCell<Option<SharedString>> = const { RefCell::new(None) };
}

/// The name a control reports: its own, else the one its row offers. The first control to ask
/// spends the offer, so a row's title names one control only.
pub fn accessible_name(own: Option<&SharedString>) -> Option<SharedString> {
    let offered = OFFERED.with_borrow_mut(Option::take);
    own.cloned().or(offered)
}

/// Whether a form row offers its title now: the control asking sits in a row.
pub fn has_offer() -> bool {
    OFFERED.with_borrow(Option::is_some)
}

/// [`accessible_name`] for a control with a title of its own, such as a button's label or a
/// symbol's description. The title names it, as the label a user sees must be in its name: the
/// row's offer is spent but not taken.
pub fn titled_name(own: Option<&SharedString>, title: &str) -> Option<SharedString> {
    let name = accessible_name(own);
    if own.is_none() && !title.trim().is_empty() {
        return None;
    }
    name
}

/// `child`, its first control named `label` unless the app named it.
pub fn labelled(label: SharedString, child: AnyElement) -> Labelled {
    Labelled { label, child }
}

pub struct Labelled {
    label: SharedString,
    child: AnyElement,
}

/// Each phase offers afresh: composed controls name themselves in layout, hosted ones in paint.
fn offer<R>(label: &SharedString, phase: impl FnOnce() -> R) -> R {
    let outer = OFFERED.replace(Some(label.clone()));
    let result = phase();
    OFFERED.set(outer);
    result
}

impl Element for Labelled {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut child = std::mem::replace(&mut self.child, gpui::Empty.into_any_element());
        let layout = offer(&self.label, || child.request_layout(window, cx));
        self.child = child;
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut child = std::mem::replace(&mut self.child, gpui::Empty.into_any_element());
        offer(&self.label, || child.prepaint(window, cx));
        self.child = child;
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut child = std::mem::replace(&mut self.child, gpui::Empty.into_any_element());
        offer(&self.label, || child.paint(window, cx));
        self.child = child;
    }
}

impl IntoElement for Labelled {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_names_the_first_control_only() {
        let row: SharedString = "Wi-Fi".into();
        offer(&row, || {
            assert_eq!(accessible_name(None).as_deref(), Some("Wi-Fi"));
            assert_eq!(accessible_name(None), None);
        });
        offer(&row, || {
            assert_eq!(
                accessible_name(Some(&"Network".into())).as_deref(),
                Some("Network")
            );
            assert_eq!(accessible_name(None), None);
        });
        assert_eq!(accessible_name(None), None);
    }

    #[test]
    fn a_titled_control_spends_the_offer_without_taking_it() {
        offer(&"Wi-Fi".into(), || {
            assert_eq!(titled_name(None, "Change…"), None);
            assert_eq!(accessible_name(None), None);
        });
        offer(&"Wi-Fi".into(), || {
            assert_eq!(titled_name(None, " ").as_deref(), Some("Wi-Fi"));
        });
        offer(&"Wi-Fi".into(), || {
            assert_eq!(
                titled_name(Some(&"Network".into()), "Change…").as_deref(),
                Some("Network")
            );
        });
    }

    #[test]
    fn an_inner_offer_does_not_leak_out() {
        offer(&"Outer".into(), || {
            offer(&"Inner".into(), || {
                assert_eq!(accessible_name(None).as_deref(), Some("Inner"))
            });
            assert_eq!(accessible_name(None).as_deref(), Some("Outer"));
        });
    }
}
