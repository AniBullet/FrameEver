use frameever_project::{
    AnimatedGradientConfig, BackgroundSource, BorderConfiguration, CornerStyle,
    CursorAnimationStyle, FrameConfiguration, FrameStyle, FrameTheme, PaddingMode,
    ProjectConfiguration, ScreenMovementSpring, ShadowConfiguration,
};

use crate::i18n::n;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LookBackground {
    Wallpaper(&'static str),
    Gradient {
        from: [u16; 3],
        to: [u16; 3],
        angle: u16,
    },
    Color([u16; 3]),
    Animated(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookCursor {
    pub size: u32,
    pub ripple: bool,
    pub motion_blur: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub background: LookBackground,
    pub padding: f64,
    pub rounding: f64,
    pub shadow: (f32, f32, f32, f32),
    pub border: Option<(f32, f32)>,
    pub frame: Option<(FrameStyle, FrameTheme)>,
    pub zoom: ScreenMovementSpring,
    pub cursor: CursorAnimationStyle,
    pub pointer: LookCursor,
    pub captions: &'static str,
    pub dark_app: bool,
}

const DEFAULT_ZOOM: ScreenMovementSpring = ScreenMovementSpring::NEW_PROJECT;

pub static LOOKS: [Look; 8] = [
    Look {
        id: "smooth-demo",
        name: n!("Smooth Demo"),
        description: n!("A drifting color field, gentle zooms and a big, calm cursor."),
        background: LookBackground::Animated("Cool Candy"),
        padding: 14.0,
        rounding: 11.0,
        shadow: (50.0, 0.0, 55.0, 60.0),
        border: None,
        frame: None,
        zoom: ScreenMovementSpring {
            stiffness: 120.0,
            damping: 28.0,
            mass: 2.0,
            start_zooms_early: true,
        },
        cursor: CursorAnimationStyle::Smooth,
        pointer: LookCursor {
            size: 150,
            ripple: true,
            motion_blur: 1.0,
        },
        captions: "soft",
        dark_app: false,
    },
    Look {
        id: "mac-native",
        name: n!("Mac Native"),
        description: n!("A macOS window on a Tahoe wallpaper."),
        background: LookBackground::Wallpaper("macOS/tahoe-day-min"),
        padding: 10.0,
        rounding: 7.0,
        shadow: (40.0, 0.0, 50.0, 45.0),
        border: None,
        frame: Some((FrameStyle::MacOS, FrameTheme::Light)),
        zoom: DEFAULT_ZOOM,
        cursor: CursorAnimationStyle::Mellow,
        pointer: LookCursor {
            size: 120,
            ripple: false,
            motion_blur: 0.6,
        },
        captions: "soft",
        dark_app: false,
    },
    Look {
        id: "midnight",
        name: n!("Midnight"),
        description: n!("A deep, dark backdrop with a crisp edge."),
        background: LookBackground::Wallpaper("dark/3"),
        padding: 16.0,
        rounding: 14.0,
        shadow: (75.0, 10.0, 75.0, 70.0),
        border: Some((1.5, 14.0)),
        frame: None,
        zoom: DEFAULT_ZOOM,
        cursor: CursorAnimationStyle::Mellow,
        pointer: LookCursor {
            size: 130,
            ripple: true,
            motion_blur: 1.0,
        },
        captions: "soft",
        dark_app: true,
    },
    Look {
        id: "minimal",
        name: n!("Minimal"),
        description: n!("A quiet off-white canvas and nothing extra."),
        background: LookBackground::Color([245, 245, 247]),
        padding: 3.0,
        rounding: 2.0,
        shadow: (12.0, 0.0, 25.0, 20.0),
        border: None,
        frame: None,
        zoom: DEFAULT_ZOOM,
        cursor: CursorAnimationStyle::Mellow,
        pointer: LookCursor {
            size: 100,
            ripple: false,
            motion_blur: 0.3,
        },
        captions: "classic",
        dark_app: false,
    },
    Look {
        id: "launch-day",
        name: n!("Launch Day"),
        description: n!("A vivid gradient, snappy zooms and bold captions."),
        background: LookBackground::Animated("Good Energy"),
        padding: 18.0,
        rounding: 16.0,
        shadow: (70.0, 8.0, 65.0, 70.0),
        border: None,
        frame: None,
        zoom: ScreenMovementSpring {
            stiffness: 280.0,
            damping: 26.0,
            mass: 1.0,
            start_zooms_early: false,
        },
        cursor: CursorAnimationStyle::Fast,
        pointer: LookCursor {
            size: 170,
            ripple: true,
            motion_blur: 1.0,
        },
        captions: "highlight",
        dark_app: false,
    },
    Look {
        id: "tutorial",
        name: n!("Tutorial"),
        description: n!("Slow, steady zooms and a slow, easy cursor."),
        background: LookBackground::Wallpaper("blue/3"),
        padding: 8.0,
        rounding: 7.0,
        shadow: (35.0, 0.0, 50.0, 40.0),
        border: None,
        frame: None,
        zoom: ScreenMovementSpring {
            stiffness: 110.0,
            damping: 30.0,
            mass: 2.4,
            start_zooms_early: true,
        },
        cursor: CursorAnimationStyle::Slow,
        pointer: LookCursor {
            size: 200,
            ripple: true,
            motion_blur: 0.5,
        },
        captions: "karaoke",
        dark_app: false,
    },
    Look {
        id: "web-product",
        name: n!("Web Product"),
        description: n!("A browser window for site and app demos."),
        background: LookBackground::Gradient {
            from: [233, 238, 255],
            to: [205, 219, 255],
            angle: 160,
        },
        padding: 9.0,
        rounding: 8.0,
        shadow: (35.0, 0.0, 45.0, 45.0),
        border: None,
        frame: Some((FrameStyle::Browser, FrameTheme::Light)),
        zoom: DEFAULT_ZOOM,
        cursor: CursorAnimationStyle::Mellow,
        pointer: LookCursor {
            size: 120,
            ripple: true,
            motion_blur: 0.8,
        },
        captions: "soft",
        dark_app: false,
    },
    Look {
        id: "retro-desk",
        name: n!("Retro Desk"),
        description: n!("Warm beige and a flat, quiet frame."),
        background: LookBackground::Gradient {
            from: [236, 228, 208],
            to: [206, 193, 160],
            angle: 145,
        },
        padding: 12.0,
        rounding: 4.0,
        shadow: (35.0, 0.0, 45.0, 35.0),
        border: None,
        frame: None,
        zoom: DEFAULT_ZOOM,
        cursor: CursorAnimationStyle::Mellow,
        pointer: LookCursor {
            size: 130,
            ripple: false,
            motion_blur: 0.6,
        },
        captions: "classic",
        dark_app: false,
    },
];

pub fn apply_look(look: &Look, current: &ProjectConfiguration) -> ProjectConfiguration {
    let mut next = current.clone();
    let background = &mut next.background;
    match look.background {
        LookBackground::Wallpaper(id) => {
            if let Some(path) = crate::editor_sidebar::wallpaper_path(id) {
                background.source = BackgroundSource::Wallpaper {
                    path: Some(path.to_string_lossy().into_owned()),
                };
            }
        }
        LookBackground::Gradient { from, to, angle } => {
            background.source = BackgroundSource::Gradient {
                from,
                to,
                angle,
                noise_intensity: None,
                noise_scale: None,
                animated: None,
                animation_speed: None,
            };
        }
        LookBackground::Color(value) => {
            background.source = BackgroundSource::Color { value, alpha: 255 };
        }
        LookBackground::Animated(name) => {
            if let Some(config) = animated_background(name) {
                background.source = BackgroundSource::AnimatedGradient { config };
            }
        }
    }
    background.blur = 0.0;
    background.padding = look.padding;
    background.padding_mode = PaddingMode::Even;
    background.rounding = look.rounding;
    background.rounding_type = CornerStyle::Squircle;
    let (shadow, size, opacity, blur) = look.shadow;
    background.shadow = shadow;
    background.advanced_shadow = Some(ShadowConfiguration {
        size,
        opacity,
        blur,
    });
    background.border = look.border.map(|(width, opacity)| BorderConfiguration {
        enabled: true,
        width,
        color: [255, 255, 255],
        opacity,
    });
    background.frame = match look.frame {
        Some((style, theme)) => Some(FrameConfiguration {
            style,
            theme,
            ..background.frame.clone().unwrap_or_default()
        }),
        None => background.frame.clone().map(|frame| FrameConfiguration {
            style: FrameStyle::None,
            ..frame
        }),
    };
    next.screen_movement_spring = look.zoom;

    next.cursor.size = look.pointer.size;
    next.cursor.ripple.enabled = look.pointer.ripple;
    next.cursor.motion_blur = look.pointer.motion_blur;
    next.screen_motion_blur = look.pointer.motion_blur;
    next.cursor.animation_style = look.cursor;
    if let Some(preset) = look.cursor.preset() {
        next.cursor.tension = preset.tension;
        next.cursor.mass = preset.mass;
        next.cursor.friction = preset.friction;
    }

    if let Some(captions) = next.captions.as_mut()
        && let Some(preset) = crate::editor_tabs::CAPTION_PRESETS
            .iter()
            .find(|preset| preset.id == look.captions)
    {
        crate::editor_tabs::apply_caption_preset_settings(&mut captions.settings, preset);
    }
    next
}

pub fn take_off_look(project: &mut ProjectConfiguration, before: &ProjectConfiguration) {
    let (background, earlier) = (&mut project.background, &before.background);
    background.source = earlier.source.clone();
    background.blur = earlier.blur;
    background.padding = earlier.padding;
    background.padding_mode = earlier.padding_mode;
    background.rounding = earlier.rounding;
    background.rounding_type = earlier.rounding_type;
    background.shadow = earlier.shadow;
    background.advanced_shadow = earlier.advanced_shadow.clone();
    background.border = earlier.border.clone();
    match (background.frame.as_mut(), earlier.frame.as_ref()) {
        (Some(frame), Some(kept)) => {
            frame.style = kept.style;
            frame.theme = kept.theme;
        }
        (Some(frame), None) => {
            let from_look = FrameConfiguration {
                style: frame.style,
                theme: frame.theme,
                ..Default::default()
            };
            if *frame == from_look {
                background.frame = None;
            } else {
                frame.style = FrameStyle::None;
                frame.theme = FrameTheme::default();
            }
        }
        (None, _) => {}
    }
    project.screen_movement_spring = before.screen_movement_spring;
    project.screen_motion_blur = before.screen_motion_blur;
    let cursor = &mut project.cursor;
    cursor.size = before.cursor.size;
    cursor.ripple.enabled = before.cursor.ripple.enabled;
    cursor.motion_blur = before.cursor.motion_blur;
    cursor.animation_style = before.cursor.animation_style;
    cursor.tension = before.cursor.tension;
    cursor.mass = before.cursor.mass;
    cursor.friction = before.cursor.friction;
    if let (Some(captions), Some(earlier)) = (project.captions.as_mut(), before.captions.as_ref()) {
        let (settings, kept) = (&mut captions.settings, &earlier.settings);
        settings.preset = kept.preset.clone();
        settings.font = kept.font.clone();
        settings.font_weight = kept.font_weight;
        settings.size = kept.size;
        settings.color = kept.color.clone();
        settings.background_color = kept.background_color.clone();
        settings.background_opacity = kept.background_opacity;
        settings.outline = kept.outline;
        settings.outline_color = kept.outline_color.clone();
        settings.highlight_color = kept.highlight_color.clone();
        settings.active_word_highlight = kept.active_word_highlight;
        settings.highlight_style = kept.highlight_style.clone();
        settings.animation = kept.animation.clone();
        settings.uppercase = kept.uppercase;
        settings.fade_duration = kept.fade_duration;
    }
}

pub fn keep_edit_under_preview(
    project: &mut ProjectConfiguration,
    preview: &mut Option<(usize, ProjectConfiguration)>,
) -> bool {
    let Some((_, before)) = preview.take() else {
        return false;
    };
    take_off_look(project, &before);
    true
}

pub fn animated_background(name: &str) -> Option<AnimatedGradientConfig> {
    animated_template(name).cloned()
}

fn animated_template(name: &str) -> Option<&'static AnimatedGradientConfig> {
    static TEMPLATES: std::sync::LazyLock<Vec<frameever_project::AnimatedGradientPreset>> =
        std::sync::LazyLock::new(|| frameever_project::animated_gradient_catalog().templates);
    TEMPLATES
        .iter()
        .find(|template| template.name == name)
        .map(|template| &template.config)
}

pub fn animated_background_ends(name: &str) -> Option<([u16; 3], [u16; 3])> {
    match animated_template(name)?.color_stops.as_slice() {
        [first, .., last] => Some((first.color, last.color)),
        _ => None,
    }
}

pub fn current_look(project: &ProjectConfiguration) -> Option<&'static str> {
    LOOKS
        .iter()
        .find(|look| look_settings(&apply_look(look, project)) == look_settings(project))
        .map(|look| look.id)
}

fn look_settings(project: &ProjectConfiguration) -> serde_json::Value {
    serde_json::json!({
        "background": project.background,
        "zoom": project.screen_movement_spring,
        "cursor": [
            serde_json::to_value(project.cursor.animation_style).ok(),
            serde_json::json!(project.cursor.tension),
            serde_json::json!(project.cursor.mass),
            serde_json::json!(project.cursor.friction),
            serde_json::json!(project.cursor.size),
            serde_json::json!(project.cursor.ripple.enabled),
            serde_json::json!(project.cursor.motion_blur),
            serde_json::json!(project.screen_motion_blur),
        ],
        "captions": project.captions.as_ref().map(|captions| &captions.settings),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameever_project::{
        BackgroundSource, CursorAnimationStyle, FrameConfiguration, FrameStyle,
        ProjectConfiguration,
    };

    #[test]
    fn every_look_has_a_unique_id_and_a_name() {
        let mut ids: Vec<&str> = LOOKS.iter().map(|look| look.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), LOOKS.len());
        for look in &LOOKS {
            assert!(!look.name.is_empty());
            assert!(!look.description.is_empty());
        }
    }

    #[test]
    fn every_look_names_a_wallpaper_and_caption_preset_that_exist() {
        for look in &LOOKS {
            match look.background {
                LookBackground::Wallpaper(id) => assert!(
                    crate::editor_sidebar::WALLPAPER_NAMES.contains(&id),
                    "{}: {id}",
                    look.id
                ),
                LookBackground::Animated(name) => {
                    assert!(animated_background(name).is_some(), "{}: {name}", look.id)
                }
                _ => {}
            }
            assert!(
                crate::editor_tabs::CAPTION_PRESETS
                    .iter()
                    .any(|preset| preset.id == look.captions),
                "{}: {}",
                look.id,
                look.captions
            );
        }
    }

    #[test]
    fn a_look_styles_the_project_and_keeps_the_rest() {
        let mut project = ProjectConfiguration::for_new_project();
        project.camera.size = 33.0;
        project.cursor.size = 140;
        let look = LOOKS.iter().find(|look| look.id == "launch-day").unwrap();
        let next = apply_look(look, &project);
        assert_eq!(next.background.padding, 18.0);
        assert!(matches!(
            next.background.source,
            BackgroundSource::AnimatedGradient { .. }
        ));
        assert_eq!(next.screen_movement_spring.stiffness, 280.0);
        assert!(matches!(
            next.cursor.animation_style,
            CursorAnimationStyle::Fast
        ));
        assert_eq!(next.cursor.size, 170);
        assert!(next.cursor.ripple.enabled);
        assert_eq!(next.camera.size, 33.0);
        assert_eq!(next.cursor.cursor_type(), project.cursor.cursor_type());
        assert!(next.keyboard.is_none());
        assert_eq!(current_look(&next), Some("launch-day"));
        assert_eq!(current_look(&project), None);
        let mut slower = next.clone();
        slower.cursor.animation_style = CursorAnimationStyle::Slow;
        assert_eq!(current_look(&slower), None);
    }

    #[test]
    fn a_look_sets_the_caption_style_only_when_the_project_has_captions() {
        let project = ProjectConfiguration::for_new_project();
        let launch = LOOKS.iter().find(|look| look.id == "launch-day").unwrap();
        assert!(apply_look(launch, &project).captions.is_none());

        let mut captioned = project.clone();
        captioned.captions = Some(frameever_project::CaptionsData::default());
        let next = apply_look(launch, &captioned);
        let settings = &next.captions.as_ref().unwrap().settings;
        assert_eq!(settings.preset, "highlight");
        assert_eq!(current_look(&next), Some("launch-day"));
    }

    #[test]
    fn leaving_a_framed_look_takes_the_frame_away() {
        let project = ProjectConfiguration::for_new_project();
        let mac = LOOKS.iter().find(|look| look.id == "mac-native").unwrap();
        let framed = apply_look(mac, &project);
        assert_eq!(
            FrameConfiguration::active_style(framed.background.frame.as_ref()),
            FrameStyle::MacOS
        );
        let minimal = LOOKS.iter().find(|look| look.id == "minimal").unwrap();
        let bare = apply_look(minimal, &framed);
        assert_eq!(
            FrameConfiguration::active_style(bare.background.frame.as_ref()),
            FrameStyle::None
        );
    }

    #[test]
    fn taking_a_look_off_keeps_an_edit_made_under_it() {
        let project = ProjectConfiguration::for_new_project();
        for look in &LOOKS {
            let mut previewed = apply_look(look, &project);
            previewed.camera.size = 41.0;
            take_off_look(&mut previewed, &project);
            assert_eq!(
                look_settings(&previewed),
                look_settings(&project),
                "{}",
                look.id
            );
            assert_eq!(previewed.camera.size, 41.0, "{}", look.id);
        }
    }

    #[test]
    fn a_change_landing_under_a_hovered_look_is_kept_without_the_look() {
        let project = ProjectConfiguration::for_new_project();
        for (index, look) in LOOKS.iter().enumerate() {
            let mut shown = apply_look(look, &project);
            let mut preview = Some((index, project.clone()));
            shown.auto_zoom_pending = false;
            shown.camera.size = 37.0;
            assert!(keep_edit_under_preview(&mut shown, &mut preview));
            assert!(preview.is_none());
            assert_eq!(
                look_settings(&shown),
                look_settings(&project),
                "{}",
                look.id
            );
            assert!(!shown.auto_zoom_pending);
            assert_eq!(shown.camera.size, 37.0);
            assert!(!keep_edit_under_preview(&mut shown, &mut preview));
        }
    }

    #[test]
    fn a_screen_move_under_a_hovered_look_outlives_the_look() {
        let project = ProjectConfiguration::for_new_project();
        let moved = Some(frameever_project::XY::new(0.4, 0.6));
        let mut expected = project.clone();
        expected.background.display_position = moved;
        for (index, look) in LOOKS.iter().enumerate() {
            let mut shown = apply_look(look, &project);
            let mut preview = Some((index, project.clone()));
            shown.background.display_position = moved;
            assert!(keep_edit_under_preview(&mut shown, &mut preview));
            assert_eq!(shown.background.display_position, moved, "{}", look.id);
            assert_eq!(
                look_settings(&shown),
                look_settings(&expected),
                "{}",
                look.id
            );
        }
    }

    #[test]
    fn edits_beside_a_hovered_looks_settings_outlive_the_look() {
        let mut project = ProjectConfiguration::for_new_project();
        project.captions = Some(frameever_project::CaptionsData::default());
        project.background.frame = Some(FrameConfiguration::default());
        let nudged = Some(frameever_project::XY::new(0.3, 0.7));
        let edit = |project: &mut ProjectConfiguration| {
            project.captions.as_mut().unwrap().settings.manual_position = nudged;
            project.background.frame.as_mut().unwrap().title = "Edited".to_string();
        };
        let mut expected = project.clone();
        edit(&mut expected);
        for (index, look) in LOOKS.iter().enumerate() {
            let mut shown = apply_look(look, &project);
            let mut preview = Some((index, project.clone()));
            edit(&mut shown);
            assert!(keep_edit_under_preview(&mut shown, &mut preview));
            assert_eq!(
                serde_json::to_value(&shown).unwrap(),
                serde_json::to_value(&expected).unwrap(),
                "{}",
                look.id
            );
        }
    }

    #[test]
    fn a_frame_a_look_made_stays_once_edited_under_it() {
        let mut project = ProjectConfiguration::for_new_project();
        project.background.frame = None;
        for (index, look) in LOOKS.iter().enumerate() {
            let mut untouched = apply_look(look, &project);
            take_off_look(&mut untouched, &project);
            assert!(untouched.background.frame.is_none(), "{}", look.id);

            let mut shown = apply_look(look, &project);
            let mut preview = Some((index, project.clone()));
            if let Some(frame) = shown.background.frame.as_mut() {
                frame.title = "Edited".to_string();
            }
            assert!(keep_edit_under_preview(&mut shown, &mut preview));
            match (look.frame, shown.background.frame.as_ref()) {
                (Some(_), Some(frame)) => {
                    assert_eq!(frame.title, "Edited", "{}", look.id);
                    assert_eq!(frame.style, FrameStyle::None, "{}", look.id);
                }
                (None, None) => {}
                other => panic!("{}: {other:?}", look.id),
            }
        }
    }

    #[test]
    fn no_two_looks_look_alike() {
        for (index, a) in LOOKS.iter().enumerate() {
            for b in &LOOKS[index + 1..] {
                let same = a.background == b.background
                    && a.padding == b.padding
                    && a.rounding == b.rounding
                    && a.pointer == b.pointer;
                assert!(!same, "{} and {}", a.id, b.id);
            }
        }
    }
}
