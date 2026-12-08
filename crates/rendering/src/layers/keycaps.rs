pub fn keycap_font(style: KeycapStyle, theme: KeycapTheme) -> (&'static str, u16) {
    match (theme, style) {
        (KeycapTheme::Retro, _) => ("IBM Plex Sans", 500),
        (_, KeycapStyle::Mechanical(_)) => ("Inter Keycaps", 500),
        (_, KeycapStyle::Windows) => ("Selawik", 400),
        _ => ("Inter Keycaps", 500),
    }
}

pub const KEY_SYMBOL_FONT: &str = "Inter Keycaps";

pub fn is_key_symbol(c: char) -> bool {
    matches!(
        c,
        '⌘' | '⌥' | '⇧' | '⌃' | '⇪' | '↵' | '␣' | '▲' | '▼' | '◀' | '▶'
    ) || is_special_key(c)
}

pub fn symbol_runs(text: &str) -> Vec<(&str, bool)> {
    let mut runs: Vec<(&str, bool)> = Vec::new();
    let mut start = 0;
    let mut current = None;
    for (at, c) in text.char_indices() {
        let symbol = is_key_symbol(c);
        if current.is_some_and(|held| held != symbol) {
            runs.push((&text[start..at], current.unwrap_or(false)));
            start = at;
        }
        current = Some(symbol);
    }
    if let Some(symbol) = current {
        runs.push((&text[start..], symbol));
    }
    runs
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyLegends {
    Mac,
    Windows,
}

impl KeyLegends {
    pub fn of(platform: Option<&frameever_project::Platform>) -> Self {
        match platform {
            Some(frameever_project::Platform::MacOS) => Self::Mac,
            Some(frameever_project::Platform::Windows | frameever_project::Platform::Linux) => {
                Self::Windows
            }
            None if cfg!(target_os = "macos") => Self::Mac,
            None => Self::Windows,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeycapStyle {
    Classic,
    MacOs,
    Windows,
    Mechanical(KeyLegends),
}

impl KeycapStyle {
    pub fn from_setting(style: &str) -> Self {
        Self::from_setting_for(style, None)
    }

    pub fn from_setting_for(style: &str, platform: Option<&frameever_project::Platform>) -> Self {
        match style {
            "macos" => Self::MacOs,
            "windows" => Self::Windows,
            "mechanical" => Self::Mechanical(KeyLegends::of(platform)),
            _ => Self::Classic,
        }
    }

    pub fn is_mechanical(self) -> bool {
        matches!(self, Self::Mechanical(_))
    }

    pub fn mac_legends(self) -> bool {
        match self {
            Self::MacOs | Self::Classic => true,
            Self::Windows => false,
            Self::Mechanical(legends) => legends == KeyLegends::Mac,
        }
    }

    fn meta_word(self) -> &'static str {
        "Win"
    }

    pub fn geometry(self) -> KeycapGeometry {
        match self {
            Self::MacOs | Self::Classic => KeycapGeometry {
                radius: 0.13,
                depth: 0.035,
                inset: 0.01,
                dish: 0.0,
                sculpt: 0.0,
            },
            Self::Windows => KeycapGeometry {
                radius: 0.08,
                depth: 0.07,
                inset: 0.016,
                dish: 0.0,
                sculpt: 0.0,
            },

            Self::Mechanical(_) => KeycapGeometry {
                radius: 0.11,
                depth: 0.21,
                inset: 0.1,
                dish: 1.0,
                sculpt: 1.0,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeycapGeometry {
    pub radius: f32,
    pub depth: f32,
    pub inset: f32,

    pub dish: f32,

    pub sculpt: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeycapTheme {
    Light,
    Dark,
    Retro,
}

impl KeycapTheme {
    pub fn from_setting(theme: &str) -> Self {
        match theme {
            "light" => Self::Light,
            "retro" => Self::Retro,
            _ => Self::Dark,
        }
    }

    pub fn palette_for(self, style: KeycapStyle, cap: &Keycap) -> KeycapPalette {
        if style.is_mechanical() {
            self.mechanical_palette(cap.modifier || cap.kind == KeycapKind::Named)
        } else {
            self.palette(cap.modifier)
        }
    }

    pub fn mechanical_palette(self, modifier: bool) -> KeycapPalette {
        match (self, modifier) {
            (Self::Light, _) => KeycapPalette {
                top: [hex(0xf7f6f3), hex(0xeeece7)],
                side: [hex(0xe3e1db), hex(0xc4c1b9)],
                border: rgba(0x2a2824, 0.18),
                highlight: rgba(0xffffff, 0.9),
                label: hex(0x2b2b2d),
                legend: hex(0x4a4a4d),
                shadow: 0.5,
                grain: 0.014,
                gloss: 0.03,
            },

            (Self::Dark, _) => KeycapPalette {
                top: [hex(0x45464b), hex(0x3c3d42)],
                side: [hex(0x38393e), hex(0x232427)],
                border: rgba(0xffffff, 0.2),
                highlight: rgba(0xffffff, 0.16),
                label: hex(0xeeeef0),
                legend: hex(0xd8d8dc),
                shadow: 0.5,
                grain: 0.01,
                gloss: 0.03,
            },
            (Self::Retro, false) => KeycapPalette {
                top: [hex(0xf0e9d6), hex(0xe4dbc3)],
                side: [hex(0xd9cfb4), hex(0xb3a685)],
                border: rgba(0x3a3328, 0.24),
                highlight: rgba(0xfffdf5, 0.85),
                label: hex(0x2b2721),
                legend: hex(0x4f493f),
                shadow: 0.5,
                grain: 0.018,
                gloss: 0.02,
            },
            (Self::Retro, true) => KeycapPalette {
                top: [hex(0xaeaba2), hex(0xa29f96)],
                side: [hex(0x97948b), hex(0x76736b)],
                border: rgba(0x2c2a25, 0.28),
                highlight: rgba(0xf4f1e8, 0.6),
                label: hex(0x1f1d1a),
                legend: hex(0x2f2c28),
                shadow: 0.52,
                grain: 0.018,
                gloss: 0.02,
            },
        }
    }

    pub fn palette(self, modifier: bool) -> KeycapPalette {
        match (self, modifier) {
            (Self::Light, _) => KeycapPalette {
                top: [hex(0xfdfdfe), hex(0xeeeef1)],
                side: [hex(0xd6d6db), hex(0xb4b4bb)],
                border: rgba(0x000000, 0.14),
                highlight: rgba(0xffffff, 0.95),
                label: hex(0x2c2c2e),
                legend: hex(0x6e6e73),
                shadow: 0.5,
                grain: 0.012,
                gloss: 0.0,
            },

            (Self::Dark, _) => KeycapPalette {
                top: [hex(0x2c2c2f), hex(0x202023)],
                side: [hex(0x161618), hex(0x0b0b0c)],

                border: rgba(0xffffff, 0.26),
                highlight: rgba(0xffffff, 0.1),
                label: hex(0xf5f5f7),
                legend: hex(0xe5e5ea),
                shadow: 0.5,
                grain: 0.004,
                gloss: 0.02,
            },

            (Self::Retro, false) => KeycapPalette {
                top: [hex(0xf2ecdc), hex(0xe0d7c0)],
                side: [hex(0xc9bea2), hex(0x9f9275)],
                border: rgba(0x3a3328, 0.26),
                highlight: rgba(0xfffdf5, 0.85),
                label: hex(0x2b2721),
                legend: hex(0x5f584c),
                shadow: 0.48,
                grain: 0.016,
                gloss: 0.0,
            },
            (Self::Retro, true) => KeycapPalette {
                top: [hex(0xa8a59c), hex(0x939087)],
                side: [hex(0x84817a), hex(0x625f59)],
                border: rgba(0x2c2a25, 0.3),
                highlight: rgba(0xf4f1e8, 0.55),
                label: hex(0x1f1d1a),
                legend: hex(0x34312c),
                shadow: 0.5,
                grain: 0.016,
                gloss: 0.0,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeycapPalette {
    pub top: [[f32; 4]; 2],

    pub side: [[f32; 4]; 2],
    pub border: [f32; 4],
    pub highlight: [f32; 4],
    pub label: [f32; 4],
    pub legend: [f32; 4],

    pub shadow: f32,

    pub grain: f32,

    pub gloss: f32,
}

fn hex(value: u32) -> [f32; 4] {
    rgba(value, 1.)
}

fn rgba(value: u32, alpha: f32) -> [f32; 4] {
    [
        ((value >> 16) & 0xff) as f32 / 255.,
        ((value >> 8) & 0xff) as f32 / 255.,
        (value & 0xff) as f32 / 255.,
        alpha,
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeycapKind {
    Square,

    Named,

    Wide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegendAlign {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keycap {
    pub label: String,
    pub legend: Option<String>,
    pub modifier: bool,
    pub kind: KeycapKind,
    pub align: LegendAlign,
}

const MODIFIERS: [char; 4] = ['⌃', '⌥', '⇧', '⌘'];
const DISPLAY_ORDER: [char; 4] = ['⌘', '⌥', '⇧', '⌃'];

pub fn keycaps_for(text: &str, style: KeycapStyle) -> Vec<Keycap> {
    keys_for(text, style, false)
}

pub fn shortcut_keycaps(text: &str, style: KeycapStyle) -> Vec<Keycap> {
    keys_for(text, style, true)
}

fn keys_for(text: &str, style: KeycapStyle, shift_is_a_key: bool) -> Vec<Keycap> {
    let mut caps = Vec::new();
    let mut rest = text;
    let mut modifiers = Vec::new();
    while let Some(symbol) = rest.chars().next().filter(|c| MODIFIERS.contains(c)) {
        modifiers.push(symbol);
        rest = &rest[symbol.len_utf8()..];
    }

    modifiers.sort_by_key(|symbol| DISPLAY_ORDER.iter().position(|c| c == symbol));
    caps.extend(
        modifiers
            .into_iter()
            .map(|symbol| modifier_cap(symbol, style)),
    );

    let shortcut = (shift_is_a_key && !caps.is_empty())
        || caps
            .iter()
            .any(|cap| cap.label != "⇧" && cap.label != "Shift");
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (None, _) => {}

        (Some(single), None) if !shortcut && !caps.is_empty() && single.is_alphabetic() => {
            caps.clear();
            caps.push(single_cap(single, style));
        }
        (Some(single), None) => caps.push(single_cap(single, style)),
        (Some(_), Some(_)) if shortcut => caps.push(Keycap {
            label: rest.to_uppercase(),
            legend: None,
            modifier: false,
            kind: KeycapKind::Named,
            align: LegendAlign::Left,
        }),
        (Some(_), Some(_)) => {
            let mut typed = String::with_capacity(rest.len());
            if caps.len() == 1
                && let Some(first) = rest.chars().next().filter(|c| c.is_alphabetic())
            {
                caps.clear();
                typed.extend(first.to_uppercase());
                typed.push_str(&rest[first.len_utf8()..]);
            } else {
                typed.push_str(rest);
            }
            push_typed(&mut caps, &typed, style);
        }
    }
    caps
}

pub fn typed_keycaps(text: &str, style: KeycapStyle) -> Vec<Keycap> {
    let mut caps = Vec::new();
    push_typed(&mut caps, text, style);
    caps
}

fn push_typed(caps: &mut Vec<Keycap>, typed: &str, style: KeycapStyle) {
    let mut run = String::new();
    let flush = |caps: &mut Vec<Keycap>, run: &mut String| {
        let trimmed = run.trim_end_matches([',', '.']);
        let word = if trimmed.trim().is_empty() {
            run.clone()
        } else {
            trimmed.to_string()
        };
        run.clear();
        if !word.trim().is_empty() {
            caps.push(Keycap {
                label: word,
                legend: None,
                modifier: false,
                kind: KeycapKind::Wide,
                align: LegendAlign::Left,
            });
        }
    };
    let mut chars = typed.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '␣' => run.push(' '),
            '⇧' => match chars.peek().copied().filter(|next| next.is_alphabetic()) {
                Some(letter) => {
                    chars.next();
                    run.extend(letter.to_uppercase());
                }
                None => {
                    flush(caps, &mut run);
                    caps.push(modifier_cap(c, style));
                }
            },
            _ if MODIFIERS.contains(&c) || is_special_key(c) => {
                flush(caps, &mut run);
                let cap = if MODIFIERS.contains(&c) {
                    modifier_cap(c, style)
                } else {
                    single_cap(c, style)
                };

                if caps.last() != Some(&cap) {
                    caps.push(cap);
                }
            }
            _ => run.push(c),
        }
    }
    flush(caps, &mut run);
}

fn is_special_key(c: char) -> bool {
    matches!(
        c,
        '⏎' | '⇥' | '⌫' | '⌦' | '⎋' | '⇱' | '⇲' | '⇞' | '⇟' | '↑' | '↓' | '←' | '→'
    )
}

fn modifier_cap(symbol: char, style: KeycapStyle) -> Keycap {
    let (mac, pc) = match symbol {
        '⌃' => ("control", "Ctrl"),
        '⌥' => ("option", "Alt"),
        '⇧' => ("shift", "Shift"),
        _ => ("command", style.meta_word()),
    };
    match style.mac_legends() {
        true => Keycap {
            label: symbol.to_string(),
            legend: Some(mac.to_string()),
            modifier: true,
            kind: KeycapKind::Named,
            align: LegendAlign::Left,
        },
        false => Keycap {
            label: pc.to_string(),
            legend: None,
            modifier: true,
            kind: KeycapKind::Named,
            align: LegendAlign::Left,
        },
    }
}

fn single_cap(key: char, style: KeycapStyle) -> Keycap {
    let mac = style.mac_legends();

    let named = |symbol: &str, mac_word: &str, pc_word: &str, align: LegendAlign| {
        if mac {
            Keycap {
                label: symbol.to_string(),
                legend: Some(mac_word.to_string()),
                modifier: false,
                kind: KeycapKind::Named,
                align,
            }
        } else {
            Keycap {
                label: pc_word.to_string(),
                legend: None,
                modifier: false,
                kind: KeycapKind::Named,
                align: LegendAlign::Left,
            }
        }
    };
    let square = |label: String| Keycap {
        label,
        legend: None,
        modifier: false,
        kind: KeycapKind::Square,
        align: LegendAlign::Left,
    };
    match key {
        '⏎' if mac => Keycap {
            label: "↵".into(),
            legend: None,
            modifier: false,
            kind: KeycapKind::Named,
            align: LegendAlign::Left,
        },
        '⏎' => named("", "return", "Enter", LegendAlign::Left),
        '⇥' => named("⇥", "tab", "Tab", LegendAlign::Left),
        '⌫' => named("⌫", "delete", "Backspace", LegendAlign::Left),
        '⌦' => named("⌦", "delete", "Del", LegendAlign::Left),
        '⎋' => named("⎋", "esc", "Esc", LegendAlign::Left),
        '⇱' => named("", "home", "Home", LegendAlign::Left),
        '⇲' => named("", "end", "End", LegendAlign::Right),
        '⇞' => named("", "page up", "PgUp", LegendAlign::Left),
        '⇟' => named("", "page down", "PgDn", LegendAlign::Right),
        '␣' | ' ' => Keycap {
            label: String::new(),
            legend: None,
            modifier: false,
            kind: KeycapKind::Wide,
            align: LegendAlign::Left,
        },

        '↑' if mac => square("▲".into()),
        '↓' if mac => square("▼".into()),
        '←' if mac => square("◀".into()),
        '→' if mac => square("▶".into()),
        other => square(other.to_uppercase().collect()),
    }
}

pub fn label_size(cap: &Keycap, height: f32, style: KeycapStyle) -> f32 {
    let single = cap.label.chars().count() <= 1;
    let mac = style.mac_legends();

    let text = if mac { 0.33 } else { 0.34 };
    match (cap.kind, single, cap.legend.is_some()) {
        (_, _, true) => height * 0.25,
        (KeycapKind::Square, _, _) if mac && "▲▼◀▶".contains(cap.label.as_str()) => {
            height * 0.2
        }
        (KeycapKind::Named, false, _) if !mac => height * 0.27,
        _ => height * text,
    }
}

pub fn ink_height(cap: &Keycap) -> f32 {
    if cap.kind == KeycapKind::Wide && cap.label.chars().any(char::is_lowercase) {
        0.62
    } else {
        0.71
    }
}

pub fn legend_size(height: f32) -> f32 {
    height * 0.185
}

pub fn frameever_width(cap: &Keycap, height: f32, label_width: f32, legend_width: f32) -> f32 {
    match cap.kind {
        KeycapKind::Square => height.max(label_width + height * 0.5),

        KeycapKind::Named if cap.legend.is_some() && cap.label.is_empty() => {
            (height * 1.6).max(legend_width + height * 0.5)
        }
        KeycapKind::Named if cap.legend.is_some() => {
            (height * 1.32).max(label_width.max(legend_width) + height * 0.55)
        }
        KeycapKind::Named => (height * 1.2).max(label_width + height * 0.62),
        KeycapKind::Wide if cap.label.is_empty() => height * 3.2,
        KeycapKind::Wide => (height * 1.6).max(label_width + height * 0.75),
    }
}

pub fn frameever_gap(height: f32) -> f32 {
    height * 0.16
}

pub fn press_depth(since: f64) -> f32 {
    const DOWN: f64 = 0.08;
    const UP: f64 = 0.22;
    const DEPTH: f64 = 0.55;
    if !(0.0..DOWN + UP).contains(&since) {
        return 0.;
    }
    let smooth = |t: f64| t * t * (3. - 2. * t);
    if since < DOWN {
        (DEPTH * smooth(since / DOWN)) as f32
    } else {
        (DEPTH * (1. - smooth((since - DOWN) / UP))) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(text: &str, style: KeycapStyle) -> Vec<(String, Option<String>, KeycapKind)> {
        keycaps_for(text, style)
            .into_iter()
            .map(|cap| (cap.label, cap.legend, cap.kind))
            .collect()
    }

    #[test]
    fn a_shortcut_is_one_key_per_modifier_then_its_key() {
        assert_eq!(
            labels("⇧⌘P", KeycapStyle::MacOs),
            vec![
                ("⌘".into(), Some("command".into()), KeycapKind::Named),
                ("⇧".into(), Some("shift".into()), KeycapKind::Named),
                ("P".into(), None, KeycapKind::Square),
            ]
        );
        assert_eq!(
            labels("⌃⇧⌘P", KeycapStyle::Windows),
            vec![
                ("Win".into(), None, KeycapKind::Named),
                ("Shift".into(), None, KeycapKind::Named),
                ("Ctrl".into(), None, KeycapKind::Named),
                ("P".into(), None, KeycapKind::Square),
            ]
        );
        assert_eq!(labels("⌘c", KeycapStyle::Windows)[1].0, "C");
    }

    #[test]
    fn a_shortcut_made_by_hand_keeps_shift_as_a_key() {
        let made = |text: &str| -> Vec<String> {
            shortcut_keycaps(text, KeycapStyle::MacOs)
                .into_iter()
                .map(|cap| cap.label)
                .collect()
        };
        assert_eq!(made("⇧F5"), ["⇧", "F5"]);
        assert_eq!(made("⇧⇥"), ["⇧", "⇥"]);
        assert_eq!(made("⇧A"), ["⇧", "A"]);
        assert_eq!(
            shortcut_keycaps("⇧F5", KeycapStyle::Windows)[1],
            keycaps_for("⌃F5", KeycapStyle::Windows)[1]
        );

        for text in ["⌘B", "⌘⇧P", "⌃F5", "⌃⌥⇧⌘⏎", "F5", "⏎", "a⇧b", ""] {
            for style in [KeycapStyle::MacOs, KeycapStyle::Windows] {
                assert_eq!(
                    shortcut_keycaps(text, style),
                    keycaps_for(text, style),
                    "{text}"
                );
            }
        }

        for style in [KeycapStyle::MacOs, KeycapStyle::Windows] {
            assert_eq!(keycaps_for("⇧A", style), keycaps_for("A", style));
            assert_eq!(keycaps_for("⇧F5", style), typed_keycaps("F5", style));
        }
    }

    #[test]
    fn named_keys_print_the_way_each_keyboard_does() {
        assert_eq!(labels("⏎", KeycapStyle::MacOs)[0].0, "↵");
        assert_eq!(
            labels("⎋", KeycapStyle::MacOs)[0],
            ("⎋".into(), Some("esc".into()), KeycapKind::Named)
        );
        assert_eq!(labels("←", KeycapStyle::MacOs)[0].0, "◀");
        assert_eq!(
            keycaps_for("⌘", KeycapStyle::MacOs)[0].align,
            LegendAlign::Left
        );
        assert_eq!(labels("⏎", KeycapStyle::Windows)[0].0, "Enter");
        assert_eq!(labels("⌫", KeycapStyle::Windows)[0].0, "Backspace");
        let space = keycaps_for("␣", KeycapStyle::MacOs);
        assert_eq!(space[0].kind, KeycapKind::Wide);
        assert!(space[0].label.is_empty());
    }

    #[test]
    fn typed_text_is_one_long_key_and_keeps_its_case() {
        assert_eq!(
            labels("hello", KeycapStyle::MacOs),
            vec![("hello".into(), None, KeycapKind::Wide)]
        );
        assert_eq!(labels("a", KeycapStyle::MacOs)[0].0, "A");
        assert!(keycaps_for("", KeycapStyle::MacOs).is_empty());

        assert_eq!(
            labels("⇧i'll", KeycapStyle::MacOs),
            vec![("I'll".into(), None, KeycapKind::Wide)]
        );

        assert_eq!(labels("⇧;0", KeycapStyle::MacOs)[0].0, "⇧");
        assert_eq!(labels("⇧;0", KeycapStyle::MacOs)[1].0, ";0");

        assert_eq!(
            labels("⌫e,", KeycapStyle::MacOs),
            vec![
                ("⌫".into(), Some("delete".into()), KeycapKind::Named),
                ("e".into(), None, KeycapKind::Wide),
            ]
        );
        assert_eq!(
            labels("hi⏎there", KeycapStyle::Windows),
            vec![
                ("hi".into(), None, KeycapKind::Wide),
                ("Enter".into(), None, KeycapKind::Named),
                ("there".into(), None, KeycapKind::Wide),
            ]
        );
        assert_eq!(labels("my⇧name", KeycapStyle::MacOs)[0].0, "myName");

        assert_eq!(labels("hi.", KeycapStyle::MacOs)[0].0, "hi");
        assert_eq!(labels(".", KeycapStyle::MacOs)[0].0, ".");
        assert_eq!(labels(",", KeycapStyle::Windows)[0].0, ",");

        let first = typed_keycaps("l", KeycapStyle::MacOs);
        assert_eq!(
            (first[0].label.as_str(), first[0].kind),
            ("l", KeycapKind::Wide)
        );
        assert_eq!(typed_keycaps("⇧i", KeycapStyle::MacOs)[0].label, "I");

        let arrows = format!("{}x", "←".repeat(17));
        assert_eq!(
            labels(&arrows, KeycapStyle::MacOs),
            vec![
                ("◀".into(), None, KeycapKind::Square),
                ("x".into(), None, KeycapKind::Wide),
            ]
        );
        assert_eq!(
            labels("⇧a", KeycapStyle::MacOs),
            vec![("A".into(), None, KeycapKind::Square)]
        );

        assert_eq!(
            labels("⌘F5", KeycapStyle::Windows)[1],
            ("F5".into(), None, KeycapKind::Named)
        );
    }

    #[test]
    fn keys_are_at_least_square_and_grow_with_their_label() {
        let square = &keycaps_for("a", KeycapStyle::MacOs)[0];
        assert_eq!(frameever_width(square, 80., 20., 0.), 80.);
        let named = &keycaps_for("⏎", KeycapStyle::Windows)[0];
        assert!(frameever_width(named, 80., 120., 0.) > 120.);
        let space = &keycaps_for("␣", KeycapStyle::MacOs)[0];
        assert_eq!(frameever_width(space, 80., 0., 0.), 256.);
    }

    #[test]
    fn a_struck_key_dips_and_springs_back() {
        assert_eq!(press_depth(-0.01), 0.);
        assert_eq!(press_depth(0.), 0.);
        assert!((press_depth(0.08) - 0.55).abs() < 1e-6);
        assert!(press_depth(0.04) > 0. && press_depth(0.04) < 0.55);
        assert!(press_depth(0.2) > 0. && press_depth(0.2) < 0.55);
        assert_eq!(press_depth(0.3), 0.);
        assert_eq!(press_depth(1.), 0.);
    }

    #[test]
    fn every_theme_keeps_its_label_readable_on_its_key() {
        fn luminance(c: [f32; 4]) -> f32 {
            let f = |v: f32| {
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
        }
        for theme in [KeycapTheme::Light, KeycapTheme::Dark, KeycapTheme::Retro] {
            for (modifier, palette) in [false, true].into_iter().flat_map(|modifier| {
                [
                    (modifier, theme.palette(modifier)),
                    (modifier, theme.mechanical_palette(modifier)),
                ]
            }) {
                for face in palette.top {
                    let (a, b) = (luminance(face), luminance(palette.label));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(ratio >= 4.5, "{theme:?} {modifier}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn key_symbols_print_in_one_face_and_words_in_the_keys_own() {
        assert_eq!(symbol_runs("⇧"), vec![("⇧", true)]);
        assert_eq!(symbol_runs("Shift"), vec![("Shift", false)]);
        assert_eq!(
            symbol_runs("a⌘⇧b"),
            vec![("a", false), ("⌘⇧", true), ("b", false)]
        );
        assert!(symbol_runs("").is_empty());
        for symbol in "⌘⌥⇧⌃⇪↵⏎⇥⌫⌦⎋▲▼◀▶↑↓←→".chars() {
            assert!(is_key_symbol(symbol), "{symbol}");
        }
        assert!(!is_key_symbol('A') && !is_key_symbol(';'));
    }

    #[test]
    fn a_mechanical_keyboard_is_a_tall_sculpted_set() {
        let mechanical = KeycapStyle::from_setting("mechanical");
        assert!(mechanical.is_mechanical());
        let geometry = mechanical.geometry();
        assert_eq!(geometry.sculpt, 1.0);
        assert!(geometry.depth > KeycapStyle::Windows.geometry().depth);
        for style in [KeycapStyle::MacOs, KeycapStyle::Windows] {
            assert_eq!(style.geometry().sculpt, 0.0, "{style:?}");
        }

        let letter = &keycaps_for("a", mechanical)[0];
        let named = &keycaps_for("⏎", mechanical)[0];
        let shift = &keycaps_for("⇧⌘a", mechanical)
            .into_iter()
            .find(|cap| cap.label == "⇧" || cap.label == "Shift")
            .unwrap();
        for theme in [KeycapTheme::Light, KeycapTheme::Dark, KeycapTheme::Retro] {
            let letters = theme.palette_for(mechanical, letter);
            assert_eq!(
                letters == theme.palette_for(mechanical, named),
                theme != KeycapTheme::Retro,
                "{theme:?}"
            );
            assert_eq!(
                theme.palette_for(mechanical, named),
                theme.palette_for(mechanical, shift),
                "{theme:?}"
            );

            assert_eq!(
                theme.palette_for(KeycapStyle::MacOs, letter),
                theme.palette(false)
            );
        }

        for (platform, command_label) in [
            (frameever_project::Platform::MacOS, "⌘"),
            (frameever_project::Platform::Windows, "Win"),
        ] {
            let style = KeycapStyle::from_setting_for("mechanical", Some(&platform));
            assert_eq!(keycaps_for("⌘c", style)[0].label, command_label);
            assert_eq!(
                style.mac_legends(),
                matches!(platform, frameever_project::Platform::MacOS)
            );
        }
        assert_eq!(mechanical.mac_legends(), cfg!(target_os = "macos"));
        assert_eq!(
            keycap_font(mechanical, KeycapTheme::Dark).0,
            KEY_SYMBOL_FONT
        );
    }
}
