mod dsp;
mod engine;
mod sink;

use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

use crate::Mood;
use engine::Engine;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cue {
    Key,
    Erase,
    Nav,
    Submit,
    Scan(bool),
    Fail,
    Grant,
    Cancel,
    Fade,
}

enum Msg {
    Mood(Mood),
    Cue(Cue),
    Active(bool),
}

pub struct Sound {
    tx: Sender<Msg>,
    done: Receiver<()>,
}

impl Sound {
    pub fn open(device: Option<String>, volume: f32) -> Option<Sound> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("ttycanvas-audio".into())
            .spawn(move || {
                let _done: Sender<()> = done_tx;
                // ALSA reports to stderr, which is the screen being drawn on.
                let _quiet = alsa::Output::local_error_handler();
                if let Some(sink) = sink::open(device.as_deref()) {
                    let engine = Engine::new(sink.rate as f32, volume);
                    sink::run(sink, engine, rx);
                }
            })
            .ok()?;
        Some(Sound { tx, done })
    }

    pub fn mood(&self, mood: Mood) {
        let _ = self.tx.send(Msg::Mood(mood));
    }

    pub fn cue(&self, cue: Cue) {
        let _ = self.tx.send(Msg::Cue(cue));
    }

    pub fn set_active(&self, active: bool) {
        let _ = self.tx.send(Msg::Active(active));
    }

    pub fn finish(self) {
        let _ = self.tx.send(Msg::Cue(Cue::Fade));
        let _ = self.done.recv_timeout(Duration::from_millis(1200));
    }
}

fn drain(rx: &Receiver<Msg>, engine: &mut Engine, active: &mut bool) {
    loop {
        match rx.try_recv() {
            Ok(Msg::Mood(m)) => engine.sync(m),
            Ok(Msg::Cue(c)) => engine.cue(c),
            Ok(Msg::Active(a)) => *active = a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                engine.cue(Cue::Fade);
                return;
            }
        }
    }
}
