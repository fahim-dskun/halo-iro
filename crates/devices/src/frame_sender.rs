//! Merges per-channel writes into whole-device frames on a background thread, for controllers
//! that only take or only show complete frames.
use halo_core_types::{Color, DeviceError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Wait after the first changed channel, so the rest of the same frame can arrive.
const GATHER: Duration = Duration::from_millis(4);
const RETRY: Duration = Duration::from_millis(500);

/// The device end of a [`FrameSender`]. It lives on the sender thread.
pub trait FrameSink: Send + 'static {
    /// Sends one color list per channel; a channel nobody has written yet is empty.
    fn send(&mut self, channels: &[Vec<Color>]) -> Result<(), DeviceError>;
    /// Runs once when the driver closes.
    fn close(&mut self) {}
}

struct State {
    channels: Vec<Vec<Color>>,
    dirty: bool,
    stop: bool,
    error: Option<DeviceError>,
}

pub struct FrameSender {
    shared: Arc<(Mutex<State>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

fn poisoned(_: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io("frame sender stopped".into())
}

impl FrameSender {
    /// `keepalive` resends the last frame after that much silence.
    pub fn new(channels: usize, keepalive: Option<Duration>, sink: impl FrameSink) -> Self {
        let shared = Arc::new((
            Mutex::new(State {
                channels: vec![Vec::new(); channels],
                dirty: false,
                stop: false,
                error: None,
            }),
            Condvar::new(),
        ));
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || run(&shared, keepalive, sink))
        };
        Self {
            shared,
            thread: Some(thread),
        }
    }

    /// Queues one channel. Returns the error of an earlier failed frame, if there was one.
    pub fn set(&self, channel: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let mut s = self.shared.0.lock().map_err(poisoned)?;
        let slot = s
            .channels
            .get_mut(channel)
            .ok_or(DeviceError::InvalidChannel(channel))?;
        if slot != leds {
            *slot = leds.to_vec();
            s.dirty = true;
            self.shared.1.notify_one();
        }
        s.error.take().map_or(Ok(()), Err)
    }
}

impl Drop for FrameSender {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.0.lock() {
            s.stop = true;
        }
        self.shared.1.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &(Mutex<State>, Condvar), keepalive: Option<Duration>, mut sink: impl FrameSink) {
    let (lock, wake) = shared;
    let mut sent_at: Option<Instant> = None;
    let mut retry_at: Option<Instant> = None;
    while let Ok(mut s) = lock.lock() {
        // A queued frame still goes out before closing, so a final color is not lost.
        if s.stop && (!s.dirty || retry_at.is_some()) {
            break;
        }
        let now = Instant::now();
        let due = if s.dirty {
            Some(retry_at.unwrap_or(now))
        } else {
            keepalive.zip(sent_at).map(|(k, at)| at + k)
        };
        match due {
            Some(at) if at <= now => {}
            Some(at) => {
                drop(wake.wait_timeout(s, at - now));
                continue;
            }
            None => {
                drop(wake.wait(s));
                continue;
            }
        }
        if s.dirty {
            drop(s);
            std::thread::sleep(GATHER);
            let Ok(again) = lock.lock() else { break };
            s = again;
        }
        let frame = s.channels.clone();
        s.dirty = false;
        drop(s);
        let result = sink.send(&frame);
        sent_at = Some(Instant::now());
        retry_at = None;
        if let Err(e) = result {
            retry_at = Some(Instant::now() + RETRY);
            if let Ok(mut s) = lock.lock() {
                s.dirty = true;
                s.error = Some(e);
            }
        }
    }
    sink.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Sender};

    struct Recorder(Sender<Option<Vec<Vec<Color>>>>, bool);
    impl FrameSink for Recorder {
        fn send(&mut self, channels: &[Vec<Color>]) -> Result<(), DeviceError> {
            let _ = self.0.send(Some(channels.to_vec()));
            if std::mem::take(&mut self.1) {
                return Err(DeviceError::Io("first frame fails".into()));
            }
            Ok(())
        }
        fn close(&mut self) {
            let _ = self.0.send(None);
        }
    }
    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn sends_the_last_frame_then_closes() {
        let (tx, rx) = channel();
        let sender = FrameSender::new(2, None, Recorder(tx, false));
        sender.set(0, &[Color::WHITE]).unwrap();
        sender.set(1, &[Color::BLACK]).unwrap();
        assert!(sender.set(2, &[Color::WHITE]).is_err());
        drop(sender);
        let all: Vec<_> = rx.iter().collect();
        assert_eq!(all.last(), Some(&None));
        assert_eq!(
            all[all.len() - 2],
            Some(vec![vec![Color::WHITE], vec![Color::BLACK]])
        );
    }

    #[test]
    fn keepalive_repeats_an_unchanged_frame() {
        let (tx, rx) = channel();
        let sender = FrameSender::new(1, Some(Duration::from_millis(20)), Recorder(tx, false));
        sender.set(0, &[Color::WHITE]).unwrap();
        for _ in 0..3 {
            let frame = rx.recv_timeout(WAIT).unwrap();
            assert_eq!(frame, Some(vec![vec![Color::WHITE]]));
        }
    }

    #[test]
    fn failed_frames_are_retried_and_reported() {
        let (tx, rx) = channel();
        let sender = FrameSender::new(1, None, Recorder(tx, true));
        sender.set(0, &[Color::WHITE]).unwrap();
        assert!(rx.recv_timeout(WAIT).unwrap().is_some());
        assert!(rx.recv_timeout(WAIT).unwrap().is_some());
        assert!(sender.set(0, &[Color::WHITE]).is_err());
        assert!(sender.set(0, &[Color::WHITE]).is_ok());
    }
}
