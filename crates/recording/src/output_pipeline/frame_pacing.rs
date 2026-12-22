//! Repeats the last frame while a Windows video source is stalled, so the
//! encoder keeps a steady track, without taking the timestamp of a frame that
//! is only late.
//!
//! The Windows encoder loops used to repeat the last frame as soon as one
//! frame interval passed without a new one, stamped one interval after it:
//! the slot a slightly late real frame is stamped for. The real frame then
//! landed on the same timestamp and the muxer moved it by one tick, so a
//! camera with ordinary arrival jitter recorded duplicated frames followed by
//! frames shown for 11 µs (16 of 262 in real-capture run 39000141528).

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

/// Frame intervals of silence before the last frame is repeated. A repeat is
/// stamped one interval after the previous frame and sent once a frame for
/// that slot would be two intervals late.
const STALL_INTERVALS: u32 = 3;
const CLOCK_HELD_FRAMES: usize = 2;

pub(crate) enum Paced<F> {
    Frame(F, Duration),
    Repeat(Duration),
    End,
}

pub(crate) struct FramePacer<F> {
    interval: Duration,
    clock: Option<Clock>,
    held: VecDeque<F>,
    dropped: u64,
    last: Option<LastFrame>,
    paused_since: Option<Instant>,
    #[cfg(windows)]
    stop_cut: Option<super::core::StopCut>,
}

struct Clock {
    start: Option<(Instant, Duration)>,
    tick: u32,
    ended: bool,
}

struct LastFrame {
    timestamp: Duration,
    arrived: Instant,
    repeats: u32,
}

impl<F> FramePacer<F> {
    pub(crate) fn new(frame_rate: u32) -> Self {
        Self {
            interval: Duration::from_secs_f64(1.0 / f64::from(frame_rate.max(1))),
            clock: None,
            held: VecDeque::new(),
            dropped: 0,
            last: None,
            paused_since: None,
            #[cfg(windows)]
            stop_cut: None,
        }
    }

    pub(crate) fn on_fixed_clock(mut self) -> Self {
        self.clock = Some(Clock {
            start: None,
            tick: 0,
            ended: false,
        });
        self
    }

    pub(crate) fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }

    fn next_on_clock(
        &mut self,
        rx: &Receiver<Option<(F, Duration)>>,
        paused: &AtomicBool,
    ) -> Paced<F> {
        let interval = self.interval;
        let Some(clock) = self.clock.as_mut() else {
            return Paced::End;
        };
        if clock.ended && self.held.is_empty() {
            return Paced::End;
        }
        let Some((start, first)) = clock.start else {
            return match rx.recv() {
                Ok(Some((frame, timestamp))) => {
                    clock.start = Some((Instant::now(), timestamp));
                    clock.tick = 1;
                    Paced::Frame(frame, timestamp)
                }
                _ => Paced::End,
            };
        };
        let mut start = start;
        loop {
            if clock.ended {
                let timestamp = first + interval * clock.tick;
                clock.tick += 1;
                return match self.held.pop_front() {
                    Some(frame) => Paced::Frame(frame, timestamp),
                    None => Paced::End,
                };
            }
            if paused.load(Ordering::Acquire) {
                let since = Instant::now();
                while paused.load(Ordering::Acquire) {
                    match rx.recv_timeout(interval / 2) {
                        Ok(Some(_)) => self.dropped += 1,
                        Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                            clock.ended = true;
                            return Paced::End;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
                start += since.elapsed();
                clock.start = Some((start, first));
            }
            #[cfg(windows)]
            let stopped = self
                .stop_cut
                .as_ref()
                .is_some_and(|cut| cut.excludes(Instant::now(), interval));
            #[cfg(not(windows))]
            let stopped = false;
            let now = Instant::now();
            let due = start + interval * clock.tick;
            if now >= due + interval * 2 {
                let behind = ((now - start).as_secs_f64() / interval.as_secs_f64()) as u32;
                clock.tick = behind.max(clock.tick);
            }
            let due = start + interval * clock.tick;
            let wait = due.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(Some((frame, _))) => {
                    self.held.push_back(frame);
                    if self.held.len() > CLOCK_HELD_FRAMES {
                        self.held.pop_front();
                        self.dropped += 1;
                    }
                    continue;
                }
                Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                    clock.ended = true;
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() < due {
                continue;
            }
            let timestamp = first + interval * clock.tick;
            clock.tick += 1;
            return match self.held.pop_front() {
                Some(frame) => Paced::Frame(frame, timestamp),
                None if stopped => continue,
                None => Paced::Repeat(timestamp),
            };
        }
    }

    #[cfg(windows)]
    pub(crate) fn stopping_at(mut self, stop_cut: Option<super::core::StopCut>) -> Self {
        self.stop_cut = stop_cut;
        self
    }

    /// Blocks until a frame arrives, the source has been silent long enough
    /// to repeat the last one, or the stream ends. Nothing repeats while
    /// `paused`. Frame timestamps exclude paused time, so on resume the last
    /// frame counts as having arrived that much later, and repeats continue
    /// on its grid two intervals behind real time: a source that sends
    /// nothing until the screen changes still gets the resumed span. Waits
    /// are cut to half an interval so a pause is timed to within that.
    pub(crate) fn next(
        &mut self,
        rx: &Receiver<Option<(F, Duration)>>,
        paused: &AtomicBool,
    ) -> Paced<F> {
        if self.clock.is_some() {
            return self.next_on_clock(rx, paused);
        }
        let slice = self.interval / 2;
        loop {
            let is_paused = paused.load(Ordering::Acquire);
            match (is_paused, self.paused_since) {
                (true, None) => self.paused_since = Some(Instant::now()),
                (false, Some(since)) => {
                    if let Some(last) = self.last.as_mut() {
                        last.arrived += since.elapsed();
                    }
                    self.paused_since = None;
                }
                _ => {}
            }
            let due = self
                .last
                .as_ref()
                .map(|last| last.arrived + self.interval * (STALL_INTERVALS + last.repeats));
            #[cfg(windows)]
            let stopped = self
                .stop_cut
                .as_ref()
                .is_some_and(|cut| cut.excludes(Instant::now(), self.interval * STALL_INTERVALS));
            #[cfg(not(windows))]
            let stopped = false;
            let received = match due {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(_) if is_paused || stopped => rx.recv_timeout(slice),
                Some(due) => {
                    rx.recv_timeout(due.saturating_duration_since(Instant::now()).min(slice))
                }
            };
            match received {
                Ok(Some((frame, timestamp))) => {
                    // The pause so far happened before this frame; if it
                    // continues, the next call times it from now.
                    self.paused_since = None;
                    self.last = Some(LastFrame {
                        timestamp,
                        arrived: Instant::now(),
                        repeats: 0,
                    });
                    return Paced::Frame(frame, timestamp);
                }
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Paced::End,
                Err(RecvTimeoutError::Timeout) => {
                    if is_paused || stopped || due.is_some_and(|due| Instant::now() < due) {
                        continue;
                    }
                    let Some(last) = self.last.as_mut() else {
                        continue;
                    };
                    last.repeats += 1;
                    return Paced::Repeat(last.timestamp + self.interval * last.repeats);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc::sync_channel};

    // Long intervals so a loaded runner's oversleep (tens of ms) never
    // reaches the three-interval stall in the jitter test.
    const FPS: u32 = 5;
    const INTERVAL: Duration = Duration::from_millis(200);

    fn at(n: u32) -> Duration {
        INTERVAL * n
    }

    #[test]
    fn the_fixed_clock_sends_one_frame_per_tick_and_repeats_through_stalls() {
        let (tx, rx) = sync_channel(64);
        let mut pacer = FramePacer::new(FPS).on_fixed_clock();
        let paused = AtomicBool::new(false);
        tx.send(Some((0u32, at(100)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(0, ts) if ts == at(100)));
        let sender = std::thread::spawn(move || {
            std::thread::sleep(INTERVAL / 2);
            tx.send(Some((1, at(101)))).unwrap();
            tx.send(Some((2, at(101)))).unwrap();
            std::thread::sleep(INTERVAL * 3);
            tx.send(None).unwrap();
        });
        let mut seen = Vec::new();
        loop {
            match pacer.next(&rx, &paused) {
                Paced::Frame(n, ts) => seen.push((Some(n), ts)),
                Paced::Repeat(ts) => seen.push((None, ts)),
                Paced::End => break,
            }
        }
        sender.join().unwrap();
        assert_eq!(seen[0], (Some(1), at(101)));
        assert_eq!(seen[1], (Some(2), at(102)));
        assert!(seen.len() >= 3, "{seen:?}");
        for (index, (frame, ts)) in seen.iter().enumerate().skip(2) {
            assert_eq!(*frame, None);
            assert_eq!(*ts, at(102 + index as u32 - 1));
        }
        assert_eq!(pacer.take_dropped(), 0);
    }

    #[test]
    fn the_fixed_clock_keeps_every_frame_of_a_full_rate_source_that_arrives_in_pairs() {
        let (tx, rx) = sync_channel(64);
        let mut pacer = FramePacer::new(FPS).on_fixed_clock();
        let paused = AtomicBool::new(false);
        tx.send(Some((0u32, at(0)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(0, _)));
        let sender = std::thread::spawn(move || {
            std::thread::sleep(INTERVAL / 2);
            for pair in 0..4u32 {
                tx.send(Some((pair * 2 + 1, at(pair * 2 + 1)))).unwrap();
                tx.send(Some((pair * 2 + 2, at(pair * 2 + 2)))).unwrap();
                std::thread::sleep(INTERVAL * 2);
            }
            tx.send(None).unwrap();
        });
        let mut seen = Vec::new();
        for _ in 0..8 {
            match pacer.next(&rx, &paused) {
                Paced::Frame(n, _) => seen.push(Some(n)),
                Paced::Repeat(_) => seen.push(None),
                Paced::End => break,
            }
        }
        sender.join().unwrap();
        assert_eq!(seen, (1..=8).map(Some).collect::<Vec<_>>());
        assert_eq!(pacer.take_dropped(), 0);
    }

    #[test]
    fn the_fixed_clock_holds_one_spare_frame_and_drops_the_oldest_beyond_it() {
        let (tx, rx) = sync_channel(64);
        let mut pacer = FramePacer::new(FPS).on_fixed_clock();
        let paused = AtomicBool::new(false);
        tx.send(Some((0u32, at(0)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(0, _)));
        for n in 1..=5u32 {
            tx.send(Some((n, at(n)))).unwrap();
        }
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(4, ts) if ts == at(1)));
        tx.send(None).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(5, ts) if ts == at(2)));
        assert!(matches!(pacer.next(&rx, &paused), Paced::End));
        assert_eq!(pacer.take_dropped(), 3);
    }

    #[test]
    fn jittered_frames_pass_through_without_repeats() {
        let (tx, rx) = sync_channel(64);
        let sender = std::thread::spawn(move || {
            for n in 0..10u32 {
                // Frames arrive up to three quarters of an interval late.
                std::thread::sleep(if n % 2 == 0 {
                    INTERVAL + INTERVAL * 3 / 4
                } else {
                    INTERVAL / 4
                });
                tx.send(Some((n, at(n)))).unwrap();
            }
            tx.send(None).unwrap();
        });
        let mut pacer = FramePacer::new(FPS);
        let paused = AtomicBool::new(false);
        let mut seen = Vec::new();
        loop {
            match pacer.next(&rx, &paused) {
                Paced::Frame(n, ts) => seen.push((n, ts)),
                Paced::Repeat(ts) => panic!("repeat at {ts:?} for a frame that was only late"),
                Paced::End => break,
            }
        }
        sender.join().unwrap();
        assert_eq!(seen, (0..10).map(|n| (n, at(n))).collect::<Vec<_>>());
    }

    #[test]
    fn a_stall_repeats_the_last_frame_on_its_grid_behind_real_time() {
        let (tx, rx) = sync_channel(4);
        let mut pacer = FramePacer::new(FPS);
        let paused = AtomicBool::new(false);
        tx.send(Some((7u32, at(10)))).unwrap();
        let start = Instant::now();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(7, ts) if ts == at(10)));
        let Paced::Repeat(first) = pacer.next(&rx, &paused) else {
            panic!("expected a repeat");
        };
        assert_eq!(first, at(11));
        assert!(start.elapsed() >= INTERVAL * STALL_INTERVALS);
        let Paced::Repeat(second) = pacer.next(&rx, &paused) else {
            panic!("expected a repeat");
        };
        assert_eq!(second, at(12));
        assert!(start.elapsed() >= INTERVAL * (STALL_INTERVALS + 1));
        // The source resumes with a frame captured after the stall.
        tx.send(Some((8, at(16)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(8, ts) if ts == at(16)));
    }

    #[cfg(windows)]
    #[test]
    fn late_stop_cut_stops_repeating_the_last_frame_after_the_stop_request() {
        let (tx, rx) = sync_channel(4);
        let cut = super::super::core::StopCut::default();
        let mut pacer = FramePacer::new(FPS).stopping_at(Some(cut.clone()));
        let paused = AtomicBool::new(false);
        tx.send(Some((7u32, at(10)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(7, ts) if ts == at(10)));
        assert!(cut.mark());
        let ender = std::thread::spawn(move || {
            std::thread::sleep(INTERVAL * (STALL_INTERVALS + 6));
            tx.send(None).unwrap();
        });
        let mut repeats = Vec::new();
        loop {
            match pacer.next(&rx, &paused) {
                Paced::Repeat(ts) => repeats.push(ts),
                Paced::End => break,
                Paced::Frame(..) => panic!("no frame was sent"),
            }
        }
        ender.join().unwrap();
        assert!(
            repeats.len() <= 1,
            "repeats after the stop request: {repeats:?}"
        );
    }

    #[test]
    fn nothing_repeats_while_paused() {
        let (tx, rx) = sync_channel(4);
        let mut pacer = FramePacer::new(FPS);
        let paused = AtomicBool::new(false);
        tx.send(Some((1u32, at(0)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(1, _)));
        paused.store(true, Ordering::Release);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(INTERVAL * 8);
            tx.send(Some((2, at(40)))).unwrap();
            tx.send(None).unwrap();
        });
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(2, ts) if ts == at(40)));
        assert!(matches!(pacer.next(&rx, &paused), Paced::End));
        sender.join().unwrap();
    }

    #[test]
    fn repeats_resume_after_a_pause_on_the_last_frames_grid() {
        let (tx, rx) = sync_channel(4);
        let mut pacer = FramePacer::new(FPS);
        let paused = Arc::new(AtomicBool::new(false));
        tx.send(Some((1u32, at(5)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(1, _)));
        let start = Instant::now();
        paused.store(true, Ordering::Release);
        let resumer = {
            let paused = paused.clone();
            std::thread::spawn(move || {
                std::thread::sleep(INTERVAL * 6);
                paused.store(false, Ordering::Release);
            })
        };
        // A static screen: nothing arrives after the resume either.
        let Paced::Repeat(first) = pacer.next(&rx, &paused) else {
            panic!("expected a repeat after the resume");
        };
        assert_eq!(first, at(6));
        assert!(start.elapsed() >= INTERVAL * (6 + STALL_INTERVALS));
        let Paced::Repeat(second) = pacer.next(&rx, &paused) else {
            panic!("expected a repeat");
        };
        assert_eq!(second, at(7));
        resumer.join().unwrap();
        drop(tx);
    }

    #[test]
    fn a_frame_that_arrives_while_paused_ends_the_pause_adjustment() {
        let (tx, rx) = sync_channel(4);
        let mut pacer = FramePacer::new(FPS);
        let paused = AtomicBool::new(false);
        tx.send(Some((1u32, at(0)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(1, _)));
        paused.store(true, Ordering::Release);
        tx.send(Some((2, at(1)))).unwrap();
        assert!(matches!(pacer.next(&rx, &paused), Paced::Frame(2, _)));
        let arrived = Instant::now();
        paused.store(false, Ordering::Release);
        std::thread::sleep(INTERVAL * 6);
        // Frame 2 has been up for six intervals: its first repeat is overdue.
        let Paced::Repeat(first) = pacer.next(&rx, &paused) else {
            panic!("expected a repeat");
        };
        assert_eq!(first, at(2));
        assert!(arrived.elapsed() < INTERVAL * 8);
        drop(tx);
    }

    #[test]
    fn the_stream_ends_on_none_or_disconnect() {
        let paused = AtomicBool::new(false);
        let (tx, rx) = sync_channel::<Option<(u32, Duration)>>(1);
        tx.send(None).unwrap();
        assert!(matches!(
            FramePacer::new(FPS).next(&rx, &paused),
            Paced::End
        ));
        drop(tx);
        assert!(matches!(
            FramePacer::new(FPS).next(&rx, &paused),
            Paced::End
        ));
    }
}
