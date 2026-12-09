use serde::{Deserialize, Serialize};
use specta::Type;

pub const ZOOM_RANGE: (f64, f64) = (1.0, 3.0);

fn unit_zoom() -> f64 {
    1.0
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FramingFit {
    #[default]
    Fill,
    Fit,
}

#[derive(Type, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Framing {
    pub fit: FramingFit,
    #[serde(default = "unit_zoom")]
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
}

impl Default for Framing {
    fn default() -> Self {
        Self {
            fit: FramingFit::Fill,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    Main,
    Track(usize),
}

impl Picture {
    pub fn index(self) -> usize {
        match self {
            Self::Main => 0,
            Self::Track(track) => track + 1,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Main,
            index => Self::Track(index - 1),
        }
    }
}

impl Framing {
    pub fn dragged(&self, delta: [f32; 2], slack: [f32; 2]) -> Self {
        let pan = self.pan();
        let moved = |current: f32, delta: f32, slack: f32| {
            if delta.is_finite() && slack > 1e-3 {
                (current + delta / slack).clamp(-1.0, 1.0)
            } else {
                current
            }
        };
        Self {
            pan_x: f64::from(moved(pan[0], delta[0], slack[0])),
            pan_y: f64::from(moved(pan[1], delta[1], slack[1])),
            ..*self
        }
    }

    pub fn zoomed_by(&self, factor: f64) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return *self;
        }
        Self {
            zoom: (self.held_zoom() * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
            ..*self
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn held_zoom(&self) -> f64 {
        let zoom = if self.zoom.is_finite() {
            self.zoom
        } else {
            1.0
        };
        zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1)
    }

    pub fn zoom(&self) -> f32 {
        self.held_zoom() as f32
    }

    pub fn pan(&self) -> [f32; 2] {
        [self.pan_x, self.pan_y].map(|value| {
            if value.is_finite() {
                value.clamp(-1.0, 1.0) as f32
            } else {
                0.0
            }
        })
    }
}

const VISIBLE_OPACITY: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneArea {
    pub window: [f32; 4],
    pub slack: [f32; 2],
    pub opacity: f32,
}

impl PaneArea {
    pub fn is_showing(&self) -> bool {
        self.opacity > VISIBLE_OPACITY
    }

    fn holds(&self, x: f32, y: f32) -> bool {
        self.is_showing()
            && x >= self.window[0]
            && x < self.window[2]
            && y >= self.window[1]
            && y < self.window[3]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pictures {
    pub areas: Vec<PaneArea>,
}

impl Pictures {
    pub fn hit(&self, x: f32, y: f32) -> Option<Picture> {
        self.top_down()
            .find(|picture| self.area(*picture).is_some_and(|area| area.holds(x, y)))
    }

    pub fn top_down(&self) -> impl Iterator<Item = Picture> + '_ {
        (1..self.areas.len())
            .map(Picture::from_index)
            .chain(std::iter::once(Picture::Main))
    }

    pub fn area(&self, picture: Picture) -> Option<&PaneArea> {
        self.areas.get(picture.index())
    }

    pub fn tracks(&self) -> usize {
        self.areas.len().saturating_sub(1)
    }
}
