use std::sync::mpsc::Receiver;

use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, ValueOr};

use super::engine::Engine;
use super::{drain, Cue, Msg};

pub struct Sink {
    pcm: PCM,
    pub rate: u32,
    period: usize,
    name: String,
}

pub fn open(device: Option<&str>) -> Option<Sink> {
    let mut names = Vec::new();
    match device {
        Some(d) => names.push(d.to_string()),
        None => {
            names.push("default".to_string());
            for card in alsa::card::Iter::new().flatten() {
                names.push(format!("plughw:{}", card.get_index()));
            }
        }
    }
    names.iter().find_map(|name| try_open(name).ok())
}

fn try_open(name: &str) -> alsa::Result<Sink> {
    let pcm = PCM::new(name, Direction::Playback, false)?;
    configure(&pcm)?;
    let (rate, period) = {
        let hw = pcm.hw_params_current()?;
        (hw.get_rate()?, hw.get_period_size()? as usize)
    };
    {
        let sw = pcm.sw_params_current()?;
        sw.set_start_threshold((period * 2) as i64)?;
        pcm.sw_params(&sw)?;
    }
    Ok(Sink {
        pcm,
        rate,
        period,
        name: name.to_string(),
    })
}

fn configure(pcm: &PCM) -> alsa::Result<()> {
    let hw = HwParams::any(pcm)?;
    hw.set_channels(2)?;
    hw.set_rate_near(48_000, ValueOr::Nearest)?;
    hw.set_format(Format::s16())?;
    hw.set_access(Access::RWInterleaved)?;
    hw.set_period_size_near(512, ValueOr::Nearest)?;
    hw.set_buffer_size_near(2048)?;
    pcm.hw_params(&hw)
}

impl Sink {
    fn write(&self, buf: &[i16]) -> bool {
        let Ok(io) = self.pcm.io_i16() else {
            return false;
        };
        let mut offset = 0;
        while offset < buf.len() {
            match io.writei(&buf[offset..]) {
                Ok(frames) => offset += frames * 2,
                Err(e) => {
                    if self.pcm.try_recover(e, true).is_err() {
                        return false;
                    }
                }
            }
        }
        true
    }
}

pub fn run(mut sink: Sink, mut engine: Engine, rx: Receiver<Msg>) {
    while play(&sink, &mut engine, &rx) {
        let name = std::mem::take(&mut sink.name);
        drop(sink);
        match reopen(&name, &mut engine, &rx) {
            Some(s) => sink = s,
            None => return,
        }
    }
}

fn play(sink: &Sink, engine: &mut Engine, rx: &Receiver<Msg>) -> bool {
    let mut samples = vec![0.0f32; sink.period * 2];
    let mut pcm = vec![0i16; sink.period * 2];
    let mut active = true;
    loop {
        drain(rx, engine, &mut active);
        if !active {
            return true;
        }
        engine.render(&mut samples);
        for (dst, src) in pcm.iter_mut().zip(&samples) {
            *dst = (src.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        }
        if !sink.write(&pcm) {
            return false;
        }
        if engine.finished() {
            let _ = sink.pcm.drain();
            return false;
        }
    }
}

fn reopen(name: &str, engine: &mut Engine, rx: &Receiver<Msg>) -> Option<Sink> {
    let mut active = false;
    loop {
        match rx.recv().ok()? {
            Msg::Active(a) => active = a,
            Msg::Mood(m) => engine.sync(m),
            Msg::Cue(Cue::Fade) => return None,
            Msg::Cue(_) => {}
        }
        if active {
            if let Ok(sink) = try_open(name) {
                return Some(sink);
            }
        }
    }
}
