//! Haptics through `UIFeedbackGenerator`s attached to the GPUI view, kept prepared so a touch's
//! feedback lands without the engine's spin-up latency.

use std::cell::RefCell;

use gpui::{App, Window};
use objc2::rc::{Retained, Weak};
use objc2_ui_kit::{
    UIFeedbackGenerator, UIImpactFeedbackGenerator, UIImpactFeedbackStyle,
    UINotificationFeedbackGenerator, UINotificationFeedbackType, UISelectionFeedbackGenerator,
    UIView,
};

use crate::core::haptics::Haptic;
use crate::platform::ios::plan::Generator;
use crate::platform::ios::uikit::gpui_view;

struct Generators {
    view: Weak<UIView>,
    selection: Option<Retained<UISelectionFeedbackGenerator>>,
    impacts: [Option<Retained<UIImpactFeedbackGenerator>>; 3],
    notification: Option<Retained<UINotificationFeedbackGenerator>>,
    /// The last generator played: the one a touch-down most likely leads to again.
    recent: Option<Generator>,
}

thread_local! {
    static GENERATORS: RefCell<Option<Generators>> = const { RefCell::new(None) };
}

fn with_generators<R>(view: &UIView, run: impl FnOnce(&mut Generators) -> R) -> R {
    GENERATORS.with_borrow_mut(|slot| {
        let stale = slot.as_ref().is_none_or(|held| {
            held.view
                .load()
                .is_none_or(|held| !std::ptr::eq(&*held, view))
        });
        if stale {
            *slot = Some(Generators {
                view: Weak::from(view),
                selection: None,
                impacts: [None, None, None],
                notification: None,
                recent: None,
            });
        }
        run(slot.as_mut().expect("filled above"))
    })
}

impl Generators {
    fn generator(&mut self, view: &UIView, kind: Generator) -> Retained<UIFeedbackGenerator> {
        match kind {
            Generator::Selection => Retained::into_super(
                self.selection
                    .get_or_insert_with(|| {
                        UISelectionFeedbackGenerator::feedbackGeneratorForView(view)
                    })
                    .clone(),
            ),
            Generator::Impact(weight) => {
                let style = match weight {
                    0 => UIImpactFeedbackStyle::Light,
                    1 => UIImpactFeedbackStyle::Medium,
                    _ => UIImpactFeedbackStyle::Heavy,
                };
                let slot = &mut self.impacts[usize::from(weight.min(2))];
                Retained::into_super(
                    slot.get_or_insert_with(|| {
                        UIImpactFeedbackGenerator::feedbackGeneratorWithStyle_forView(style, view)
                    })
                    .clone(),
                )
            }
            Generator::Notification(_) => Retained::into_super(
                self.notification
                    .get_or_insert_with(|| {
                        UINotificationFeedbackGenerator::feedbackGeneratorForView(view)
                    })
                    .clone(),
            ),
        }
    }
}

pub(crate) fn play(haptic: Haptic, window: &mut Window, _: &mut App) {
    let view = gpui_view(window);
    let kind = Generator::from(haptic);
    with_generators(&view, |generators| {
        let generator = generators.generator(&view, kind);
        generators.recent = Some(kind);
        if let Some(selection) = generator.downcast_ref::<UISelectionFeedbackGenerator>() {
            selection.selectionChanged();
        } else if let Some(impact) = generator.downcast_ref::<UIImpactFeedbackGenerator>() {
            impact.impactOccurred();
        } else if let Some(notification) =
            generator.downcast_ref::<UINotificationFeedbackGenerator>()
        {
            let kind = match kind {
                Generator::Notification(0) => UINotificationFeedbackType::Success,
                Generator::Notification(1) => UINotificationFeedbackType::Warning,
                _ => UINotificationFeedbackType::Error,
            };
            notification.notificationOccurred(kind);
        }
        // Prepared again, as the next one often follows soon: a stepper held, a list scrubbed.
        generator.prepare();
    });
}

pub(crate) fn prepare(haptic: Haptic, window: &mut Window, _: &mut App) {
    let view = gpui_view(window);
    with_generators(&view, |generators| {
        generators
            .generator(&view, Generator::from(haptic))
            .prepare();
    });
}

/// On touch-down: wakes the generator the app played last, as the touch likely plays it again.
pub(crate) fn prepare_recent(window: &Window) {
    let recent = GENERATORS.with_borrow(|slot| slot.as_ref().and_then(|held| held.recent));
    let Some(kind) = recent else {
        return;
    };
    let view = gpui_view(window);
    with_generators(&view, |generators| {
        generators.generator(&view, kind).prepare()
    });
}
