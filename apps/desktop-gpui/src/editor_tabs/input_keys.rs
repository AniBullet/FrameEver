use frameever_editor::InputSoundPreview;
use frameever_project::KeyboardSettings;
use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use super::{
    CLICK_SOUND_TYPES, CursorSlider, KEY_SOUND_PACKS, KEY_SPLITS, KEY_STYLES, KEY_THEMES,
    KeyboardSlider, SliderKey, keyboard_settings,
};
use crate::{
    editor_panels::FieldKey,
    editor_sidebar::SidebarTab,
    editor_window::EditorWindow,
    i18n::{t, tr},
    ui,
};

impl EditorWindow {
    pub(crate) fn open_key_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel_tab() != crate::editor_side_panel::PanelTab::Style {
            self.set_panel_tab(crate::editor_side_panel::PanelTab::Style, window, cx);
        }
        if let Some(index) = SidebarTab::ALL
            .iter()
            .position(|tab| *tab == SidebarTab::Keyboard)
        {
            self.select_sidebar_tab(index, window, cx);
        }
        self.ensure_field(FieldKey::KeyComposer, window, cx);
        if let Some(input) = self.field(FieldKey::KeyComposer).cloned() {
            input.update(cx, |input, cx| input.focus_and_select_all(window, cx));
        }
    }

    fn choice_row(
        &self,
        id: &'static str,
        labels: Vec<&'static str>,
        selected: Option<usize>,
        on_select: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ui::SegmentedControl::editor(
            &self.theme,
            id,
            labels
                .into_iter()
                .enumerate()
                .map(|(index, label)| ui::SegmentOption::new(tr(label), Some(index) == selected))
                .collect(),
        )
        .stretch()
        .on_select(
            cx.listener(move |this, index: &usize, window, cx| on_select(this, *index, window, cx)),
        )
        .into_any_element()
    }

    pub(super) fn render_key_style(
        &self,
        settings: &KeyboardSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let style = KEY_STYLES
            .iter()
            .position(|(value, _)| *value == settings.style);
        let key_theme = KEY_THEMES
            .iter()
            .position(|(value, _)| *value == settings.theme);
        ui::Field::section(&theme, t!("Key style"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.choice_row(
                        "keyboard-style",
                        KEY_STYLES.iter().map(|(_, label)| *label).collect(),
                        style,
                        |this, index, window, cx| {
                            let Some((value, _)) = KEY_STYLES.get(index) else {
                                return;
                            };
                            let value = value.to_string();
                            this.set_keyboard_setting("keyboard-style", window, cx, move |s| {
                                s.style = value
                            });
                        },
                        cx,
                    ))
                    .child(self.choice_row(
                        "keyboard-theme",
                        KEY_THEMES.iter().map(|(_, label)| *label).collect(),
                        key_theme,
                        |this, index, window, cx| {
                            let Some((value, _)) = KEY_THEMES.get(index) else {
                                return;
                            };
                            let value = value.to_string();
                            this.set_keyboard_setting("keyboard-theme", window, cx, move |s| {
                                s.theme = value
                            });
                        },
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_type_keys(
        &self,
        settings: &KeyboardSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some(input) = self.field(FieldKey::KeyComposer).cloned() else {
            return div().into_any_element();
        };
        let has_text = !input.read(cx).text().trim().is_empty();
        let split = KEY_SPLITS
            .iter()
            .position(|(value, _)| *value == settings.typing_split);
        let add = input.clone();
        ui::Field::section(&theme, t!("Type keys"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        ui::TextInput::plain(&theme, "keyboard-composer", &input)
                            .flex(true)
                            .padding_x(px(12.))
                            .padding_y(px(8.))
                            .text_size(px(14.))
                            .height(px(72.))
                            .bg(Hsla::from(theme.card))
                            .border(Hsla::from(theme.editor.line)),
                    )
                    .child(ui::Field::editor_row(&theme, t!("Show as")).child(
                        div().w(px(180.)).child(self.choice_row(
                            "keyboard-typing-split",
                            KEY_SPLITS.iter().map(|(_, label)| *label).collect(),
                            split,
                            |this, index, window, cx| {
                                let Some((value, _)) = KEY_SPLITS.get(index) else {
                                    return;
                                };
                                let value = value.to_string();
                                this.set_keyboard_setting(
                                    "keyboard-typing-split",
                                    window,
                                    cx,
                                    move |s| s.typing_split = value,
                                );
                            },
                            cx,
                        )),
                    ))
                    .child(
                        ui::Button::plain(
                            &theme,
                            "keyboard-add-keys",
                            ui::ButtonVariant::Gray,
                            ui::ButtonSize::Md,
                        )
                        .label(t!("Add keys at playhead"))
                        .full_width()
                        .disabled(!has_text)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let text = add.read(cx).text().to_string();
                                let at = this.playhead;
                                if this.add_typed_keys(&text, at, window, cx) {
                                    add.update(cx, |input, cx| input.set_text("", cx));
                                }
                            },
                        )),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_key_sounds(
        &self,
        settings: &KeyboardSettings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let on = settings.key_sounds;
        let pack = KEY_SOUND_PACKS
            .iter()
            .position(|(value, _)| *value == settings.key_sound_type);
        ui::Field::section(&theme, t!("Key sounds"))
            .value(
                ui::Toggle::plain(&theme, "keyboard-sounds", on)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_keyboard_setting("keyboard-sounds", window, cx, move |s| {
                            s.key_sounds = !on
                        });
                        if !on {
                            let settings = keyboard_settings(&this.project);
                            crate::app_sounds::audition(
                                InputSoundPreview::Keys(settings.key_sound_type),
                                settings.key_sound_volume,
                            );
                        }
                    }))
                    .into_any_element(),
            )
            .child(div().when(on, |this| {
                this.flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.choice_row(
                        "keyboard-sound-pack",
                        KEY_SOUND_PACKS.iter().map(|(_, label)| *label).collect(),
                        pack,
                        |this, index, window, cx| {
                            let Some((value, _)) = KEY_SOUND_PACKS.get(index) else {
                                return;
                            };
                            let value = *value;
                            this.set_keyboard_setting(
                                "keyboard-sound-pack",
                                window,
                                cx,
                                move |s| s.key_sound_type = value,
                            );
                            crate::app_sounds::audition(
                                InputSoundPreview::Keys(value),
                                keyboard_settings(&this.project).key_sound_volume,
                            );
                        },
                        cx,
                    ))
                    .child(self.slider_field(
                        t!("Volume"),
                        SliderKey::Keyboard(KeyboardSlider::SoundVolume),
                        "%",
                        cx,
                    ))
            }))
            .into_any_element()
    }

    pub(super) fn render_click_sounds(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let cursor = &self.project.cursor;
        let on = cursor.click_sounds;
        let kind = CLICK_SOUND_TYPES
            .iter()
            .position(|(value, _)| *value == cursor.click_sound_type);
        ui::Field::section(&theme, t!("Click sounds"))
            .value(
                ui::Toggle::plain(&theme, "cursor-click-sounds", on)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_project("cursor-click-sounds", window, cx, move |project| {
                            project.cursor.click_sounds = !on;
                            true
                        });
                        if !on {
                            let cursor = &this.project.cursor;
                            crate::app_sounds::audition(
                                InputSoundPreview::Clicks(cursor.click_sound_type),
                                cursor.click_sound_volume,
                            );
                        }
                    }))
                    .into_any_element(),
            )
            .child(div().when(on, |this| {
                this.flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.choice_row(
                        "cursor-click-sound-type",
                        CLICK_SOUND_TYPES.iter().map(|(_, label)| *label).collect(),
                        kind,
                        |this, index, window, cx| {
                            let Some((value, _)) = CLICK_SOUND_TYPES.get(index) else {
                                return;
                            };
                            let value = *value;
                            this.edit_project("cursor-click-sound-type", window, cx, move |p| {
                                p.cursor.click_sound_type = value;
                                true
                            });
                            crate::app_sounds::audition(
                                InputSoundPreview::Clicks(value),
                                this.project.cursor.click_sound_volume,
                            );
                        },
                        cx,
                    ))
                    .child(self.slider_field(
                        t!("Volume"),
                        SliderKey::Cursor(CursorSlider::ClickSoundVolume),
                        "%",
                        cx,
                    ))
            }))
            .into_any_element()
    }
}
