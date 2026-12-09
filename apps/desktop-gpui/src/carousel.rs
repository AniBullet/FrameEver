pub(crate) const SLIDE_MS: u32 = 380;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Auto,
    Pinned,
}

#[derive(Clone, Debug)]
pub(crate) struct Carousel {
    loops: Vec<u32>,
    active: usize,
    elapsed: u32,
    mode: Mode,
    hover: bool,
    focus: bool,
    reduced_motion: bool,
    playing_once: bool,
    slide: Option<Slide>,
}

#[derive(Clone, Copy, Debug)]
struct Slide {
    from: usize,
    elapsed: u32,
}

impl Carousel {
    pub(crate) fn new(loops: Vec<u32>, reduced_motion: bool) -> Self {
        Self {
            loops,
            active: 0,
            elapsed: 0,
            mode: Mode::Auto,
            hover: false,
            focus: false,
            reduced_motion,
            playing_once: false,
            slide: None,
        }
    }

    pub(crate) fn open_on(mut self, index: usize) -> Self {
        if index < self.loops.len() {
            self.active = index;
            self.mode = Mode::Pinned;
        }
        self
    }

    pub(crate) fn sliding(&self) -> bool {
        self.slide.is_some()
    }

    pub(crate) fn active(&self) -> usize {
        self.active
    }

    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }

    pub(crate) fn tick(&mut self, dt_ms: u32) {
        if let Some(slide) = &mut self.slide {
            slide.elapsed += dt_ms;
            if slide.elapsed >= SLIDE_MS {
                self.slide = None;
            }
        }
        if !self.animating_picture() {
            return;
        }
        self.elapsed += dt_ms;
        let length = self.loop_ms();
        if self.elapsed < length {
            return;
        }
        let excess = self.elapsed - length;
        if self.playing_once {
            self.playing_once = false;
            self.elapsed = 0;
        } else if self.mode == Mode::Auto && self.loops.len() > 1 {
            let next = (self.active + 1) % self.loops.len();
            self.go_to(next);
            self.elapsed = excess;
        } else {
            self.elapsed = excess % length;
        }
    }

    pub(crate) fn select(&mut self, index: usize) {
        if index >= self.loops.len() {
            return;
        }
        self.mode = Mode::Pinned;
        self.go_to(index);
    }

    pub(crate) fn step(&mut self, delta: i32) {
        let count = self.loops.len() as i32;
        if count == 0 {
            return;
        }
        let next = (self.active as i32 + delta).rem_euclid(count) as usize;
        self.select(next);
    }

    pub(crate) fn pin(&mut self) {
        self.mode = Mode::Pinned;
    }

    pub(crate) fn set_hover(&mut self, hover: bool) {
        self.hover = hover;
    }

    pub(crate) fn set_focus(&mut self, focus: bool) {
        self.focus = focus;
    }

    pub(crate) fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if reduced_motion {
            self.elapsed = 0;
            self.playing_once = false;
            self.slide = None;
        }
    }

    pub(crate) fn play_once(&mut self) {
        if self.reduced_motion {
            self.elapsed = 0;
            self.playing_once = true;
        }
    }

    pub(crate) fn paused(&self) -> bool {
        self.hover || (self.focus && self.mode == Mode::Auto)
    }

    pub(crate) fn animating(&self) -> bool {
        self.slide.is_some() || self.animating_picture()
    }

    pub(crate) fn shows_play_button(&self) -> bool {
        self.reduced_motion && !self.playing_once
    }

    pub(crate) fn progress(&self) -> f32 {
        match self.loop_ms() {
            0 => 0.,
            length => self.elapsed as f32 / length as f32,
        }
    }

    pub(crate) fn position_ms(&self) -> u32 {
        self.elapsed
    }

    pub(crate) fn strip_position(&self, ease: impl Fn(f32) -> f32) -> f32 {
        match self.slide {
            Some(slide) => {
                let progress = (slide.elapsed as f32 / SLIDE_MS as f32).clamp(0., 1.);
                slide.from as f32 + (self.active as f32 - slide.from as f32) * ease(progress)
            }
            None => self.active as f32,
        }
    }

    fn animating_picture(&self) -> bool {
        (!self.reduced_motion || self.playing_once) && !self.paused()
    }

    fn loop_ms(&self) -> u32 {
        self.loops.get(self.active).copied().unwrap_or(0).max(1)
    }

    fn go_to(&mut self, index: usize) {
        let from = self.active;
        self.active = index;
        self.elapsed = 0;
        self.playing_once = false;
        self.slide = (!self.reduced_motion && from != index).then_some(Slide { from, elapsed: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto() -> Carousel {
        Carousel::new(vec![1000, 2000, 1500], false)
    }

    fn linear(progress: f32) -> f32 {
        progress
    }

    #[test]
    fn it_can_open_on_a_tab_without_sliding_and_stays_there() {
        let mut carousel = auto().open_on(2);
        assert_eq!(carousel.active(), 2);
        assert_eq!(carousel.mode(), Mode::Pinned);
        assert!(!carousel.sliding());
        assert_eq!(carousel.strip_position(linear), 2.);
        carousel.tick(10_000);
        assert_eq!(carousel.active(), 2);
        assert_eq!(auto().open_on(9).active(), 0);
    }

    #[test]
    fn sliding_lasts_until_the_slide_ends() {
        let mut carousel = auto();
        assert!(!carousel.sliding());
        carousel.tick(1000);
        assert!(carousel.sliding());
        carousel.tick(SLIDE_MS - 1);
        assert!(carousel.sliding());
        carousel.tick(1);
        assert!(!carousel.sliding());
    }

    #[test]
    fn the_underline_fills_with_the_loop() {
        let mut carousel = auto();
        assert_eq!(carousel.progress(), 0.);
        carousel.tick(250);
        assert!((carousel.progress() - 0.25).abs() < 1e-6);
        assert_eq!(carousel.position_ms(), 250);
        assert_eq!(carousel.active(), 0);
    }

    #[test]
    fn it_slides_to_the_next_tab_after_one_loop_and_restarts_the_fill() {
        let mut carousel = auto();
        carousel.tick(1000);
        assert_eq!(carousel.active(), 1);
        assert_eq!(carousel.progress(), 0.);
        assert_eq!(carousel.strip_position(linear), 0.);
        carousel.tick(SLIDE_MS / 2);
        let halfway = carousel.strip_position(linear);
        assert!(halfway > 0. && halfway < 1.);
        carousel.tick(SLIDE_MS);
        assert_eq!(carousel.strip_position(linear), 1.);
        assert_eq!(carousel.mode(), Mode::Auto);
    }

    #[test]
    fn the_time_past_the_end_of_a_loop_carries_into_the_next_tab() {
        let mut carousel = auto();
        carousel.tick(1300);
        assert_eq!(carousel.active(), 1);
        assert_eq!(carousel.position_ms(), 300);
    }

    #[test]
    fn after_the_last_tab_it_goes_back_to_the_first() {
        let mut carousel = auto();
        carousel.tick(1000);
        carousel.tick(2000);
        carousel.tick(1500);
        assert_eq!(carousel.active(), 0);
    }

    #[test]
    fn hover_pauses_and_leaving_resumes() {
        let mut carousel = auto();
        carousel.tick(400);
        carousel.set_hover(true);
        assert!(carousel.paused());
        assert!(!carousel.animating());
        carousel.tick(5000);
        assert_eq!(carousel.position_ms(), 400);
        assert_eq!(carousel.active(), 0);
        carousel.set_hover(false);
        assert!(carousel.animating());
        carousel.tick(600);
        assert_eq!(carousel.active(), 1);
    }

    #[test]
    fn keyboard_focus_pauses_until_the_first_manual_switch() {
        let mut carousel = auto();
        carousel.set_focus(true);
        assert!(carousel.paused());
        carousel.tick(5000);
        assert_eq!(carousel.position_ms(), 0);
        carousel.step(1);
        assert_eq!(carousel.active(), 1);
        assert!(!carousel.paused());
        carousel.tick(100);
        assert_eq!(carousel.position_ms(), 100);
    }

    #[test]
    fn a_click_jumps_restarts_the_fill_and_stops_auto_advance_for_good() {
        let mut carousel = auto();
        carousel.tick(500);
        carousel.select(2);
        assert_eq!(carousel.active(), 2);
        assert_eq!(carousel.mode(), Mode::Pinned);
        assert_eq!(carousel.progress(), 0.);
        carousel.tick(1500);
        assert_eq!(carousel.active(), 2);
        assert_eq!(carousel.position_ms(), 0);
        carousel.tick(700);
        assert_eq!(carousel.active(), 2);
        assert_eq!(carousel.position_ms(), 700);
        carousel.set_hover(true);
        carousel.set_hover(false);
        carousel.tick(10_000);
        assert_eq!(carousel.active(), 2);
        assert_eq!(carousel.mode(), Mode::Pinned);
    }

    #[test]
    fn clicking_the_tab_that_is_already_active_still_pins_it() {
        let mut carousel = auto();
        carousel.tick(300);
        carousel.select(0);
        assert_eq!(carousel.mode(), Mode::Pinned);
        assert_eq!(carousel.position_ms(), 0);
    }

    #[test]
    fn arrows_wrap_around_and_pin() {
        let mut carousel = auto();
        carousel.step(-1);
        assert_eq!(carousel.active(), 2);
        carousel.step(1);
        assert_eq!(carousel.active(), 0);
        carousel.step(1);
        assert_eq!(carousel.active(), 1);
        assert_eq!(carousel.mode(), Mode::Pinned);
    }

    #[test]
    fn a_click_past_the_last_tab_is_ignored() {
        let mut carousel = auto();
        carousel.select(9);
        assert_eq!(carousel.active(), 0);
        assert_eq!(carousel.mode(), Mode::Auto);
    }

    #[test]
    fn a_manual_switch_slides_unless_motion_is_reduced() {
        let mut carousel = auto();
        carousel.select(2);
        assert_eq!(carousel.strip_position(linear), 0.);
        carousel.tick(SLIDE_MS);
        assert_eq!(carousel.strip_position(linear), 2.);
    }

    #[test]
    fn reduced_motion_shows_a_still_with_play_and_never_moves() {
        let mut carousel = Carousel::new(vec![1000, 2000], true);
        assert!(carousel.shows_play_button());
        assert!(!carousel.animating());
        carousel.tick(5000);
        assert_eq!(carousel.active(), 0);
        assert_eq!(carousel.position_ms(), 0);
        carousel.select(1);
        assert_eq!(carousel.strip_position(linear), 1.);
        assert!(carousel.shows_play_button());
    }

    #[test]
    fn play_plays_the_clip_once_and_returns_to_the_still() {
        let mut carousel = Carousel::new(vec![1000, 2000], true);
        carousel.play_once();
        assert!(!carousel.shows_play_button());
        assert!(carousel.animating());
        carousel.tick(400);
        assert_eq!(carousel.position_ms(), 400);
        carousel.tick(700);
        assert!(carousel.shows_play_button());
        assert_eq!(carousel.position_ms(), 0);
        assert!(!carousel.animating());
        assert_eq!(carousel.active(), 0);
    }

    #[test]
    fn switching_tabs_while_a_clip_plays_once_stops_it() {
        let mut carousel = Carousel::new(vec![1000, 2000], true);
        carousel.play_once();
        carousel.tick(300);
        carousel.select(1);
        assert!(carousel.shows_play_button());
        assert_eq!(carousel.position_ms(), 0);
    }

    #[test]
    fn turning_reduced_motion_on_freezes_the_picture_on_its_first_frame() {
        let mut carousel = auto();
        carousel.tick(400);
        carousel.set_reduced_motion(true);
        assert_eq!(carousel.position_ms(), 0);
        assert!(carousel.shows_play_button());
        carousel.set_reduced_motion(false);
        assert!(!carousel.shows_play_button());
    }

    #[test]
    fn a_single_highlight_loops_in_place() {
        let mut carousel = Carousel::new(vec![1000], false);
        carousel.tick(1200);
        assert_eq!(carousel.active(), 0);
        assert_eq!(carousel.position_ms(), 200);
        assert_eq!(carousel.strip_position(linear), 0.);
    }

    #[test]
    fn a_paused_slide_still_finishes() {
        let mut carousel = auto();
        carousel.tick(1000);
        carousel.set_hover(true);
        carousel.tick(SLIDE_MS);
        assert_eq!(carousel.strip_position(linear), 1.);
    }

    #[test]
    fn the_slide_wrapping_back_to_the_first_tab_runs_backwards() {
        let mut carousel = Carousel::new(vec![1000, 1000], false);
        carousel.tick(1000);
        carousel.tick(SLIDE_MS);
        carousel.tick(1000);
        assert_eq!(carousel.active(), 0);
        carousel.tick(SLIDE_MS / 2);
        let position = carousel.strip_position(linear);
        assert!(position > 0. && position < 1.);
    }
}
