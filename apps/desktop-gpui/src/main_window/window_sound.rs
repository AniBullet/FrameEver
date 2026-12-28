use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, svg,
};

use super::{MainWindow, TargetType, surfaces::focus_ring};
use crate::{
    i18n::t,
    store::{self, GeneralSettings},
    ui,
};

const CHOICES: [bool; 2] = [false, true];

fn label(app_only: bool) -> &'static str {
    if app_only {
        t!("Window sound")
    } else {
        t!("All sounds")
    }
}

fn items(app_only: bool) -> Vec<ui::MenuItem> {
    CHOICES
        .map(|choice| ui::MenuItem::new(label(choice), choice == app_only))
        .into()
}

fn offered(system_audio: bool, target: Option<TargetType>) -> bool {
    system_audio && !matches!(target, Some(TargetType::CameraOnly | TargetType::AudioOnly))
}

fn save(app_only: bool) -> bool {
    store::set_store_setting(
        store::GENERAL_SETTINGS,
        "windowAudioOnly",
        serde_json::Value::Bool(app_only),
    )
}

impl MainWindow {
    pub(super) fn render_window_sound(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !crate::recording::records_app_sound()
            || !offered(self.system_audio, self.target.or(self.start_target))
        {
            return None;
        }
        let app_only = GeneralSettings::load().window_audio_only;
        let theme = self.theme;
        let tooltip = if app_only {
            t!("Window recordings keep only that app's sound")
        } else {
            t!("Window recordings keep every sound")
        };
        let entity = cx.entity();
        Some(
            ui::Menu::trigger(
                focus_ring(
                    div()
                        .id("window-sound")
                        .role(gpui::Role::ComboBox)
                        .aria_label(tooltip)
                        .aria_value(SharedString::from(label(app_only)))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(24.))
                        .px(px(6.))
                        .rounded(px(6.))
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .when(self.window_sound_menu.is_some(), |button| {
                            button.bg(theme.accent).text_color(theme.foreground)
                        })
                        .hover(move |style| style.bg(theme.accent).text_color(theme.foreground))
                        .tooltip(move |_, cx| ui::Tooltip::new(&theme, tooltip).view(cx))
                        .child(label(app_only))
                        .child(
                            svg()
                                .path("icons/chevron-down.svg")
                                .size(px(14.))
                                .text_color(theme.muted_foreground),
                        ),
                    theme,
                ),
                move |bounds, _, cx| {
                    cx.stop_propagation();
                    entity.update(cx, |this, cx| {
                        if this.device_changes_allowed(cx) {
                            this.window_sound_menu =
                                Some(ui::MenuState::anchored(*bounds, &items(app_only)));
                            cx.notify();
                        }
                    });
                },
            )
            .into_any_element(),
        )
    }

    fn choose_window_sound(&mut self, index: usize, cx: &mut Context<Self>) {
        self.window_sound_menu = None;
        if self.device_changes_allowed(cx) && !save(CHOICES[index]) {
            tracing::warn!("could not save the window sound choice");
        }
        cx.notify();
    }

    pub(super) fn window_sound_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.window_sound_menu.as_mut() else {
            return false;
        };
        match menu.on_key(key) {
            ui::MenuKey::Commit(index) => self.choose_window_sound(index, cx),
            ui::MenuKey::Dismiss => self.window_sound_menu = None,
            ui::MenuKey::Moved => {}
            ui::MenuKey::Ignored => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn render_window_sound_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.window_sound_menu.as_ref()?;
        Some(
            ui::Menu::settings(
                &self.theme,
                "window-sound-menu",
                items(GeneralSettings::load().window_audio_only),
                state,
            )
            .min_width(px(120.))
            .on_select(cx.listener(|this, index: &usize, _, cx| {
                this.choose_window_sound(*index, cx);
            }))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.window_sound_menu = None;
                cx.notify();
            }))
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_beside_system_audio_is_the_one_recordings_read() {
        let directory = tempfile::tempdir().unwrap();
        store::set_test_tauri_store_path(Some(directory.path().join("store")));
        let saved = || GeneralSettings::load().window_audio_only;
        let first = saved();
        let written = save(true);
        let app_only = saved();
        let written_again = save(false);
        let all = saved();
        store::set_test_tauri_store_path(None);
        assert!(!first && written && app_only && written_again && !all);
    }

    #[test]
    fn the_choice_is_there_before_any_window_is_picked() {
        for target in [
            None,
            Some(TargetType::Display),
            Some(TargetType::Window),
            Some(TargetType::Area),
        ] {
            assert!(offered(true, target));
            assert!(!offered(false, target));
        }
        for target in [TargetType::CameraOnly, TargetType::AudioOnly] {
            assert!(!offered(true, Some(target)));
        }
    }
}
