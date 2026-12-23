use std::{fmt, str::FromStr};

use frameever_recording::screen_capture::ScreenCaptureTarget;
use scap_targets::{
    Display, DisplayId,
    bounds::{LogicalBounds, LogicalPosition, LogicalSize},
};

pub const HELP: &str = "Capture only this part of --screen, in the units of its logicalSize from `frameever targets`, measured from the screen's top left corner";

const MIN_SIDE: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl FromStr for Area {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        let numbers = value
            .split(',')
            .map(|part| part.trim().parse::<f64>().ok().filter(|n| n.is_finite()))
            .collect::<Option<Vec<_>>>();
        let Some([x, y, width, height]) = numbers.as_deref() else {
            return Err("expected four numbers: X,Y,WIDTH,HEIGHT".to_string());
        };
        if *x < 0.0 || *y < 0.0 {
            return Err("X and Y start at 0, the screen's top left corner".to_string());
        }
        if *width < MIN_SIDE || *height < MIN_SIDE {
            return Err(format!(
                "the area must be at least {MIN_SIDE} by {MIN_SIDE}"
            ));
        }
        Ok(Self {
            x: *x,
            y: *y,
            width: *width,
            height: *height,
        })
    }
}

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{},{}", self.x, self.y, self.width, self.height)
    }
}

impl Area {
    fn fits(self, screen_width: f64, screen_height: f64) -> bool {
        self.x + self.width <= screen_width && self.y + self.height <= screen_height
    }
}

pub fn on_screen(screen: DisplayId, area: Option<Area>) -> Result<ScreenCaptureTarget, String> {
    let Some(area) = area else {
        return Ok(ScreenCaptureTarget::Display { id: screen });
    };
    let size = Display::from_id(&screen)
        .and_then(|display| display.logical_size())
        .ok_or("Could not read the screen's size")?;
    if !area.fits(size.width(), size.height()) {
        return Err(format!(
            "The area {area} does not fit on the screen, which is {} by {}",
            size.width(),
            size.height()
        ));
    }
    Ok(ScreenCaptureTarget::Area {
        screen,
        bounds: LogicalBounds::new(
            LogicalPosition::new(area.x, area.y),
            LogicalSize::new(area.width, area.height),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_reads_back_from_the_text_it_prints() {
        let area: Area = "10, 20.5,640,480".parse().unwrap();
        assert_eq!(area.to_string().parse(), Ok(area));
        for wrong in [
            "",
            "1,2,3",
            "1,2,3,4,5",
            "a,0,640,480",
            "0,0,4,480",
            "0,0,NaN,480",
            "-1,0,640,480",
        ] {
            assert!(wrong.parse::<Area>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_area_must_lie_inside_its_screen() {
        let area: Area = "1280,0,640,480".parse().unwrap();
        assert!(area.fits(1920.0, 480.0));
        assert!(!area.fits(1919.0, 480.0));
        assert!(!area.fits(1920.0, 479.0));
    }

    #[test]
    fn a_listed_screen_takes_an_area_as_its_target() {
        let screen = Display::primary().id();
        let target = on_screen(screen.clone(), "0,0,64,48".parse().ok()).unwrap();
        assert!(matches!(
            target,
            ScreenCaptureTarget::Area { bounds, .. }
                if bounds.size().width() == 64.0 && bounds.size().height() == 48.0
        ));
        assert!(on_screen(screen, "0,0,999999,48".parse().ok()).is_err());
    }
}
