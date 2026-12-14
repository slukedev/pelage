//! A page's navigation bar from its [`PageBar`]: the title, and the buttons and menus at either
//! end, grouped into shared glass capsules. Items are rebuilt only when their looks change; the
//! handlers they call are the latest painted.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use gpui::{AsyncWindowContext, SharedString};
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_foundation::{MainThreadMarker, NSArray, NSString};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIAction, UIBarButtonItem, UIBarButtonItemStyle, UIMenu,
    UINavigationItemLargeTitleDisplayMode, UIViewController,
};

use super::controller::{Shared, TabState};
use crate::controls::navigation::{Action, BarItem, PageBar, Pick};
use crate::platform::ios::controls::menu::menu_elements;
use crate::platform::ios::controls::symbol_image;
use crate::platform::ios::host::defer;
use crate::platform::ios::plan::TextStyle;
use crate::platform::ios::uikit::guard;

/// A page's bar as last applied: its looks, and the handlers its items reach.
pub(crate) struct BarState {
    looks: u64,
    large: bool,
    handlers: Rc<RefCell<Handlers>>,
}

#[derive(Default)]
struct Handlers {
    actions: HashMap<SharedString, Action>,
    picks: HashMap<SharedString, Pick>,
}

impl Handlers {
    fn collect(&mut self, item: &BarItem) {
        match item {
            BarItem::Button { id, on_click, .. } => {
                self.actions.insert(id.clone(), on_click.clone());
            }
            BarItem::Menu { id, on_pick, .. } => {
                self.picks.insert(id.clone(), on_pick.clone());
            }
            BarItem::Group(items) => items.iter().for_each(|item| self.collect(item)),
        }
    }
}

pub(super) fn apply(
    shared: &Rc<Shared>,
    state: &TabState,
    key: &SharedString,
    page: &UIViewController,
    bar: &PageBar,
) {
    let mut handlers = Handlers::default();
    for item in bar.leading.iter().chain(&bar.trailing).chain(&bar.primary) {
        handlers.collect(item);
    }
    let looks = bar.looks();
    let mut bars = state.bars.borrow_mut();
    if let Some(held) = bars.get(key).filter(|held| held.looks == looks) {
        *held.handlers.borrow_mut() = handlers;
        return;
    }
    let handlers = Rc::new(RefCell::new(handlers));
    let large = bar.large_title;
    if bars.get(key).is_some_and(|held| held.large != large) {
        shared.forget_top(state, key);
    }
    bars.insert(
        key.clone(),
        BarState {
            looks,
            large,
            handlers: handlers.clone(),
        },
    );
    drop(bars);

    let mtm = shared.mtm;
    let item = page.navigationItem();
    item.setTitle(bar.title.as_deref().map(NSString::from_str).as_deref());
    item.setLargeTitleDisplayMode(if large {
        UINavigationItemLargeTitleDisplayMode::Always
    } else {
        UINavigationItemLargeTitleDisplayMode::Never
    });
    let make = Maker {
        mtm,
        cx: &shared.cx,
        handlers: &handlers,
    };
    let leading = make.side(bar.leading.iter(), false);
    item.setLeftBarButtonItems(Some(&refs(&leading)));
    // UIKit lays out trailing items from the edge inward: the primary action comes first.
    let mut trailing = Vec::new();
    if let Some(primary) = &bar.primary {
        trailing.extend(make.group(primary, true));
    }
    let rest = make.side(bar.trailing.iter().rev(), false);
    if !trailing.is_empty() && !rest.is_empty() {
        trailing.push(UIBarButtonItem::fixedSpaceItem(mtm));
    }
    trailing.extend(rest);
    item.setRightBarButtonItems(Some(&refs(&trailing)));
}

fn refs(items: &[Retained<UIBarButtonItem>]) -> Retained<NSArray<UIBarButtonItem>> {
    let refs: Vec<&UIBarButtonItem> = items.iter().map(|item| &**item).collect();
    NSArray::from_slice(&refs)
}

struct Maker<'a> {
    mtm: MainThreadMarker,
    cx: &'a AsyncWindowContext,
    handlers: &'a Rc<RefCell<Handlers>>,
}

impl Maker<'_> {
    /// Each item its own capsule, a group's items sharing one.
    fn side<'b>(
        &self,
        items: impl Iterator<Item = &'b BarItem>,
        prominent: bool,
    ) -> Vec<Retained<UIBarButtonItem>> {
        let mut out = Vec::new();
        for item in items {
            if !out.is_empty() {
                out.push(UIBarButtonItem::fixedSpaceItem(self.mtm));
            }
            out.extend(self.group(item, prominent));
        }
        out
    }

    fn group(&self, item: &BarItem, prominent: bool) -> Vec<Retained<UIBarButtonItem>> {
        match item {
            BarItem::Group(items) => items
                .iter()
                .flat_map(|item| self.group(item, prominent))
                .collect(),
            item => vec![self.item(item, prominent)],
        }
    }

    fn item(&self, item: &BarItem, prominent: bool) -> Retained<UIBarButtonItem> {
        let mtm = self.mtm;
        let made = match item {
            BarItem::Button {
                id,
                symbol,
                label,
                enabled,
                ..
            } => {
                let block = {
                    let (cx, handlers, id) = (self.cx.clone(), self.handlers.clone(), id.clone());
                    RcBlock::new(move |_: NonNull<UIAction>| {
                        guard(|| {
                            let handler = handlers.borrow().actions.get(&id).cloned();
                            if let Some(handler) = handler {
                                defer(&cx, move |window, cx| handler(window, cx));
                            }
                        })
                    })
                };
                // SAFETY: the block is valid for the call, and UIKit copies it into the action.
                let action = unsafe {
                    UIAction::actionWithTitle_image_identifier_handler(
                        &NSString::from_str(label),
                        symbol_image(symbol, TextStyle::Body).as_deref(),
                        None,
                        RcBlock::as_ptr(&block),
                        mtm,
                    )
                };
                let made = UIBarButtonItem::initWithPrimaryAction(
                    UIBarButtonItem::alloc(mtm),
                    Some(&action),
                );
                made.setEnabled(*enabled);
                made
            }
            BarItem::Menu {
                id,
                symbol,
                entries,
                ..
            } => {
                let pick: Rc<dyn Fn(usize)> = {
                    let (cx, handlers, id) = (self.cx.clone(), self.handlers.clone(), id.clone());
                    Rc::new(move |index| {
                        let handler = handlers.borrow().picks.get(&id).cloned();
                        if let Some(handler) = handler {
                            defer(&cx, move |window, cx| handler(index, window, cx));
                        }
                    })
                };
                let menu = UIMenu::menuWithChildren(&menu_elements(mtm, entries, 0, &pick), mtm);
                let made = UIBarButtonItem::initWithImage_menu(
                    UIBarButtonItem::alloc(mtm),
                    symbol_image(symbol, TextStyle::Body).as_deref(),
                    Some(&menu),
                );
                made
            }
            BarItem::Group(_) => unreachable!("groups are flattened before items are made"),
        };
        if let BarItem::Button { label, .. } | BarItem::Menu { label, .. } = item {
            made.setAccessibilityLabel(Some(&NSString::from_str(label)), mtm);
        }
        if prominent {
            made.setStyle(UIBarButtonItemStyle::Prominent);
        }
        made
    }
}
