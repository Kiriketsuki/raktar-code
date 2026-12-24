use super::*;
use gpui::prelude::*;
use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, size};

use crate::chooser_model::{ModelRowState, ProviderLine};

const WINDOW_WIDTH: f32 = 400.0;
const WINDOW_HEIGHT: f32 = 600.0;
const MODEL_COUNT: usize = 60;

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn model_rows() -> Vec<ModelRow> {
    (0..MODEL_COUNT)
        .map(|index| {
            let name = format!("Model {index}");
            ModelRow {
                element_id: format!("chooser-model-{index}"),
                provider_id: "local".to_string(),
                model_id: format!("m{index}"),
                name: name.clone(),
                state: if index == 0 {
                    ModelRowState::Current
                } else {
                    ModelRowState::Available
                },
                selected: index == 0,
                enabled: true,
                reason: None,
                aria_label: name,
            }
        })
        .collect()
}

fn wheel(cx: &mut VisualTestContext, position: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_move(position, None::<gpui::MouseButton>, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-8_000.0))),
        ..Default::default()
    });
    draw(cx);
}

#[gpui::test]
fn chooser_popup_scrolls_sixty_models_at_window_height_600(cx: &mut TestAppContext) {
    let open_parts = cx.update(|cx| cx.new(|_| OpenPartsState::new()));
    let parts = open_parts.clone();
    let return_focus = cx.update(|cx| cx.focus_handle());
    let (view, cx) = cx.add_window_view(move |_window, cx| ChooserPopupView::new(cx, parts));
    cx.simulate_resize(size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)));
    let content = PopupContent {
        data: PopupData {
            models: model_rows(),
            modes: Vec::new(),
            provider_line: Some(ProviderLine {
                provider_id: Some("local".to_string()),
                name: "Local agent".to_string(),
                status_words: Some("Ready"),
                available: true,
                show_settings_control: false,
            }),
            mode_label: "Unrestricted".to_string(),
            mode_changing: false,
            mode_known: true,
            placement: PopupPlacement::default(),
        },
        return_focus,
    };
    view.update_in(cx, |view, window, cx| view.open_models(content, window, cx));
    draw(cx);
    let list = cx
        .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
        .expect("list");
    assert!(list.left().as_f32() >= 0.0);
    assert!(list.right().as_f32() <= WINDOW_WIDTH + 0.5);
    assert!(list.top().as_f32() >= 0.0);
    assert!(list.bottom().as_f32() <= WINDOW_HEIGHT + 0.5);
    let offset = view.read_with(cx, |view, _| view.scroll.offset());
    assert!(offset.y <= px(0.0));
    let center = list.center();
    for _ in 0..8 {
        wheel(cx, center);
    }
    let offset = view.read_with(cx, |view, _| view.scroll.offset());
    assert!(offset.y <= px(0.0));
    assert!(offset.y < px(0.0));
    let last = cx.debug_bounds("chooser-model-59").expect("last model");
    assert!(last.bottom().as_f32() <= list.bottom().as_f32() + 1.0);
    assert!(last.top().as_f32() >= list.top().as_f32() - 1.0);
}
