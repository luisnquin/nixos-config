use super::dsp::{
    coef, lerp, saw, sine, soft, square, Crusher, Decay, OnePole, Phasor, Rng, Slew, Stutter, Svf,
};
use super::Cue;
use crate::{Mood, Surge, TICK_MS};

const FPS: f32 = 1000.0 / TICK_MS as f32;
const ROOT: f32 = 36.708;
const PHRASE: u64 = 64;
const ROOTS: [i32; 4] = [0, 0, 1, -2];
const SCALE: [i32; 7] = [0, 1, 3, 5, 7, 8, 10];
const CHOIR: [i32; 4] = [24, 27, 31, 37];
const AH: [f32; 3] = [700.0, 1150.0, 2600.0];
const OO: [f32; 3] = [320.0, 800.0, 2250.0];
const GRANT: [i32; 5] = [12, 24, 31, 36, 40];

fn semitones(n: i32) -> f32 {
    2f32.powf(n as f32 / 12.0)
}

#[derive(Default)]
struct Pluck {
    carrier: Phasor,
    modulator: Phasor,
    env: Decay,
    wait: u32,
    note: Note,
}

#[derive(Clone, Copy, Default)]
struct Note {
    hz: f32,
    to: f32,
    ratio: f32,
    index: f32,
    ms: f32,
    level: f32,
    pan: f32,
    wait_ms: f32,
}

impl Pluck {
    fn run(&mut self, rate: f32) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
            return 0.0;
        }
        if !self.env.live() {
            return 0.0;
        }
        let n = self.note;
        let env = self.env.run(coef(160.0 / n.ms, rate));
        let hz = lerp(n.to, n.hz, env);
        let m = sine(self.modulator.step(hz * n.ratio, rate)) * n.index * env;
        sine(self.carrier.step(hz, rate) + m) * env * n.level
    }
}

struct Reverb {
    lines: [Vec<f32>; 4],
    pos: [usize; 4],
    damp: [OnePole; 4],
}

impl Reverb {
    fn new(rate: f32) -> Self {
        Reverb {
            lines: [0.0647, 0.0771, 0.0893, 0.1049].map(|s| vec![0.0; (s * rate) as usize + 1]),
            pos: [0; 4],
            damp: Default::default(),
        }
    }

    fn run(&mut self, x: f32, feedback: f32, damp: f32) -> [f32; 2] {
        let mut o = [0.0; 4];
        for i in 0..4 {
            o[i] = self.damp[i].low(self.lines[i][self.pos[i]], damp);
        }
        let half = o.iter().sum::<f32>() * 0.5;
        for i in 0..4 {
            self.lines[i][self.pos[i]] = x + feedback * (o[i] - half);
            self.pos[i] = (self.pos[i] + 1) % self.lines[i].len();
        }
        [o[0] + o[2], o[1] + o[3]]
    }
}

#[derive(Default)]
struct Choir {
    osc: [Phasor; 4],
    formants: [Svf; 3],
}

impl Choir {
    fn run(&mut self, root: f32, detune: f32, vowel: f32, rate: f32) -> f32 {
        let mut x = 0.0;
        for (osc, n) in self.osc.iter_mut().zip(CHOIR) {
            x += saw(osc.step(root * semitones(n) * detune, rate));
        }
        let mut out = 0.0;
        for (i, f) in self.formants.iter_mut().enumerate() {
            let hz = lerp(OO[i], AH[i], vowel);
            out += f.run(x * 0.09, hz, 6.0, rate).band / (1.0 + i as f32);
        }
        out
    }
}

#[derive(Default)]
struct Bass {
    osc: Phasor,
    hz: f32,
    env: Decay,
    filter: Svf,
}

#[derive(Default)]
struct Thump {
    osc: Phasor,
    env: Decay,
    level: f32,
}

struct Block {
    breath: f32,
    sway: f32,
    vowel: f32,
    root: f32,
    choir: f32,
    whisper: f32,
    hush: f32,
    flooded: bool,
    slow: f32,
    fast: f32,
    snap: f32,
    damp: f32,
}

pub struct Engine {
    rate: f32,
    volume: f32,
    rng: Rng,
    clock: Option<f64>,
    step: u64,
    mood: Mood,
    pattern: [Option<i32>; 16],
    root: Slew,
    wall: [Phasor; 3],
    wall_filter: Svf,
    bass: Bass,
    thump: Thump,
    choir: [Choir; 2],
    choir_level: Slew,
    whisper: [Svf; 2],
    whisper_level: Slew,
    whisper_pan: f32,
    plucks: [Pluck; 16],
    grant: [Phasor; 5],
    grant_filter: Svf,
    grant_level: Slew,
    granted: bool,
    riser: Decay,
    riser_filter: Svf,
    scan: bool,
    hush: Slew,
    static_level: Slew,
    crush: [Crusher; 2],
    stutter: Stutter,
    recut: u32,
    recover: Decay,
    tape: Decay,
    pitch: Slew,
    reverb: Reverb,
    fade: Slew,
    fade_wait: u32,
    fading: bool,
}

impl Engine {
    pub fn new(rate: f32, volume: f32) -> Self {
        Engine {
            rate,
            volume: volume.clamp(0.0, 1.0),
            rng: Rng::new(0),
            clock: None,
            step: 0,
            mood: Mood::default(),
            pattern: [None; 16],
            root: Slew { value: ROOT },
            wall: Default::default(),
            wall_filter: Svf::default(),
            bass: Bass::default(),
            thump: Thump::default(),
            choir: Default::default(),
            choir_level: Slew::default(),
            whisper: Default::default(),
            whisper_level: Slew::default(),
            whisper_pan: 0.0,
            plucks: Default::default(),
            grant: Default::default(),
            grant_filter: Svf::default(),
            grant_level: Slew::default(),
            granted: false,
            riser: Decay::default(),
            riser_filter: Svf::default(),
            scan: false,
            hush: Slew { value: 1.0 },
            static_level: Slew::default(),
            crush: Default::default(),
            stutter: Stutter::new((rate * 0.1) as usize),
            recut: 0,
            recover: Decay::default(),
            tape: Decay::default(),
            pitch: Slew { value: 1.0 },
            reverb: Reverb::new(rate),
            fade: Slew::default(),
            fade_wait: 0,
            fading: false,
        }
    }

    pub fn sync(&mut self, mood: Mood) {
        let frame = mood.frame as f64;
        match &mut self.clock {
            Some(clock) if (frame - *clock).abs() < 2.0 => {
                if mood.frame != self.mood.frame {
                    *clock += (frame - *clock) * 0.05;
                }
            }
            clock => {
                *clock = Some(frame);
                self.rng = Rng::new(mood.frame + 1);
                self.compose(mood.frame / PHRASE);
                self.step = mood.frame;
            }
        }
        if mood.surge != self.mood.surge {
            if mood.surge == Surge::Static {
                self.hit(1.0);
            }
            if self.mood.surge == Surge::Static {
                self.stutter.release();
                self.recover.fire();
            }
        }
        if let Some(x) = mood.eyes {
            self.whisper_pan = x * 2.0 - 1.0;
        }
        self.mood = mood;
    }

    pub fn cue(&mut self, cue: Cue) {
        match cue {
            Cue::Key => {
                let hz = self.scale_note(3);
                let pan = self.rng.bipolar() * 0.5;
                self.play(Note {
                    hz,
                    to: hz,
                    ratio: 3.53,
                    index: 0.35,
                    ms: 190.0,
                    level: 0.3,
                    pan,
                    wait_ms: 0.0,
                });
            }
            Cue::Erase => {
                let hz = self.scale_note(3);
                self.play(Note {
                    hz,
                    to: hz * 0.5,
                    ratio: 1.41,
                    index: 0.5,
                    ms: 130.0,
                    level: 0.26,
                    pan: 0.0,
                    wait_ms: 0.0,
                });
            }
            Cue::Nav => {
                for (n, pan, wait_ms) in [(36, -0.4, 0.0), (43, 0.4, 60.0)] {
                    let hz = self.root.value * semitones(n);
                    self.play(Note {
                        hz,
                        to: hz,
                        ratio: 2.0,
                        index: 0.25,
                        ms: 150.0,
                        level: 0.24,
                        pan,
                        wait_ms,
                    });
                }
            }
            Cue::Submit => {
                self.hit(0.7);
                self.riser.fire();
            }
            Cue::Scan(on) => self.scan = on,
            Cue::Fail => {
                self.scan = false;
                self.tape.fire();
                self.hit(1.0);
                for (n, pan) in [(12, 0.0), (18, -0.5), (25, 0.5)] {
                    let hz = self.root.value * semitones(n);
                    self.play(Note {
                        hz,
                        to: hz * 0.7,
                        ratio: 0.51,
                        index: 1.6,
                        ms: 900.0,
                        level: 0.34,
                        pan,
                        wait_ms: 0.0,
                    });
                }
            }
            Cue::Grant => {
                self.scan = false;
                self.granted = true;
                self.hit(0.6);
                self.fade_wait = (self.rate * 0.5) as u32;
            }
            Cue::Cancel => {
                self.scan = false;
                for (n, wait_ms) in [(39, 0.0), (36, 70.0), (31, 140.0)] {
                    let hz = self.root.value * semitones(n);
                    self.play(Note {
                        hz,
                        to: hz * 0.94,
                        ratio: 1.41,
                        index: 0.3,
                        ms: 220.0,
                        level: 0.26,
                        pan: 0.0,
                        wait_ms,
                    });
                }
                self.fade_wait = (self.rate * 0.25) as u32;
            }
            Cue::Fade => self.fading = true,
        }
    }

    pub fn finished(&self) -> bool {
        self.fading && self.fade_wait == 0 && self.fade.value < 1e-3
    }

    fn scale_note(&mut self, octave: i32) -> f32 {
        let n = SCALE[self.rng.roll() as usize % SCALE.len()];
        self.root.value * semitones(octave * 12 + n)
    }

    fn play(&mut self, note: Note) {
        let quiet = |p: &Pluck| {
            if p.wait > 0 {
                f32::MAX
            } else {
                p.env.value * p.note.level
            }
        };
        let Some(slot) = self
            .plucks
            .iter_mut()
            .min_by(|a, b| quiet(a).total_cmp(&quiet(b)))
        else {
            return;
        };
        *slot = Pluck {
            wait: (note.wait_ms * self.rate / 1000.0) as u32,
            note,
            ..Pluck::default()
        };
        slot.env.fire();
    }

    fn hit(&mut self, level: f32) {
        self.thump.osc.phase = 0.0;
        self.thump.level = level;
        self.thump.env.fire();
    }

    fn compose(&mut self, phrase: u64) {
        let mut rng = Rng::new((phrase + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        self.pattern = std::array::from_fn(|i| {
            let n = SCALE[rng.roll() as usize % SCALE.len()];
            let sounds = rng.unit() < if i % 2 == 0 { 0.55 } else { 0.3 };
            if i == 0 {
                Some(0)
            } else {
                sounds.then_some(n)
            }
        });
    }

    fn blip(&mut self, left: bool) {
        let (n, pan) = if left { (48, -0.6) } else { (49, 0.6) };
        let hz = self.root.value * semitones(n);
        self.play(Note {
            hz,
            to: hz,
            ratio: 1.0,
            index: 0.2,
            ms: 90.0,
            level: 0.16,
            pan,
            wait_ms: 0.0,
        });
    }

    fn on_step(&mut self, step: u64, breath: f32) {
        if step.is_multiple_of(PHRASE) {
            self.compose(step / PHRASE);
        }
        let beat = (step % 16) as usize;
        if let Some(n) = self.pattern[beat] {
            self.bass.hz = self.root.value * semitones(12 + n);
            self.bass.env.fire();
        }
        let heart = self.mood.eyes.is_some() && matches!(beat % 8, 0 | 2);
        if heart || matches!(beat, 0 | 10) {
            self.hit(if heart { 0.8 } else { 0.35 + 0.3 * breath });
        }
        if self.scan {
            self.blip(step.is_multiple_of(2));
        }
        if self.rng.unit() < 0.05 {
            let hz = self.scale_note(4);
            let pan = self.rng.bipolar() * 0.8;
            self.play(Note {
                hz,
                to: hz,
                ratio: 2.76,
                index: 0.5,
                ms: 1400.0,
                level: 0.1,
                pan,
                wait_ms: 0.0,
            });
        }
    }

    pub fn render(&mut self, out: &mut [f32]) {
        let b = self.advance(out.len() / 2);
        for frame in out.as_chunks_mut::<2>().0 {
            let tape = self.tape.run(coef(0.35, self.rate));
            let pitch = self.pitch.run(1.0 - 0.6 * tape, b.fast, b.fast);
            let root = self.root.run(b.root, b.slow, b.slow) * pitch;
            let closed = self.recover.run(coef(0.4, self.rate));

            let bass = self.bass(&b, pitch, closed);
            let drone = self.drone(&b, root, closed);
            let duck = 1.0 - 0.55 * self.thump.env.value * self.thump.level;
            let thump = self.thump();
            let choir = self.choir(&b, root, closed);
            let whisper = self.whisper(&b);
            let plucks = self.plucks();
            let riser = self.riser();
            let (grant, granted) = self.chord(&b);
            let crackle = if self.rng.unit() < 7.0 / self.rate {
                self.rng.bipolar() * 0.35
            } else {
                0.0
            };

            let room = bass * 0.25
                + whisper * 0.8
                + riser
                + grant * 0.5
                + crackle
                + (plucks[0] + plucks[1]) * 0.35
                + (choir[0] + choir[1]) * 0.5;
            let wet = self.reverb.run(room * 0.4, 0.84, b.damp);
            let centre = (drone + bass) * duck * (1.0 - 0.7 * granted)
                + thump * 0.75
                + riser
                + grant
                + crackle;
            let centre = self.tear(&b, centre);
            let flood = self
                .static_level
                .run(if b.flooded { 1.0 } else { 0.0 }, b.snap, b.fast);

            let gain = self.gain(&b);
            for (i, out) in frame.iter_mut().enumerate() {
                let towards = if i == 0 {
                    -self.whisper_pan
                } else {
                    self.whisper_pan
                };
                let side = choir[i] + wet[i] + plucks[i] + whisper * (1.0 + towards).min(1.0);
                let hiss = self.crush[i].run(self.rng.bipolar(), 5.0, 3.0) * flood * 0.5;
                *out = soft((centre + side * (1.0 - 0.6 * flood) + hiss) * 1.2) * gain;
            }
        }
    }

    fn advance(&mut self, frames: usize) -> Block {
        let rate = self.rate;
        let t = (self.clock.unwrap_or(0.0) / f64::from(FPS)) as f32;
        let breath = 0.6 + 0.4 * (t * 0.13).sin();
        let sway = (t * 0.21).sin();
        if let Some(clock) = &mut self.clock {
            *clock += frames as f64 / f64::from(rate) * f64::from(FPS);
            let now = *clock as u64;
            if now > self.step {
                self.step = now;
                self.on_step(now, breath);
            }
        }
        let eyes = self.mood.eyes.is_some();
        Block {
            breath,
            sway,
            vowel: 0.5 + 0.5 * sway,
            root: ROOT * semitones(ROOTS[(self.step / PHRASE) as usize % ROOTS.len()]),
            choir: (0.16 + 0.34 * breath) * if eyes { 1.9 } else { 1.0 },
            whisper: if eyes { 0.5 } else { 0.0 },
            hush: if self.mood.surge == Surge::Dark {
                0.0
            } else {
                1.0
            },
            flooded: self.mood.surge == Surge::Static,
            slow: coef(0.8, rate),
            fast: coef(12.0, rate),
            snap: coef(250.0, rate),
            damp: coef(3200.0, rate),
        }
    }

    fn drone(&mut self, b: &Block, root: f32, closed: f32) -> f32 {
        let rate = self.rate;
        let [low, high, fifth] = &mut self.wall;
        let body = saw(low.step(root * 1.003, rate))
            + saw(high.step(root * 1.997, rate)) * 0.7
            + square(fifth.step(root * 3.0 * (1.0 + 0.004 * b.sway), rate)) * 0.3;
        let cut = lerp(90.0, 520.0, b.breath * b.breath) * (1.0 - 0.7 * closed);
        soft(self.wall_filter.run(body, cut, 1.6, rate).low * 1.6) * 0.17
    }

    fn bass(&mut self, b: &Block, pitch: f32, closed: f32) -> f32 {
        let rate = self.rate;
        let bass = &mut self.bass;
        let env = bass.env.run(coef(1.6, rate));
        let x = saw(bass.osc.step(bass.hz * pitch, rate));
        let cut = 110.0 + (500.0 + 1500.0 * b.breath) * env * env * (1.0 - closed);
        bass.filter.run(x, cut, 2.8, rate).low * env * 0.3
    }

    fn thump(&mut self) -> f32 {
        let thump = &mut self.thump;
        let env = thump.env.run(coef(1.8, self.rate));
        let hz = 38.0 + 90.0 * env * env * env;
        sine(thump.osc.step(hz, self.rate)) * env * thump.level
    }

    fn choir(&mut self, b: &Block, root: f32, closed: f32) -> [f32; 2] {
        let target = b.choir * (1.0 - 0.8 * closed);
        let level = self.choir_level.run(target, b.slow, b.slow);
        let [left, right] = &mut self.choir;
        [
            left.run(root, 0.996, b.vowel, self.rate) * level,
            right.run(root, 1.005, b.vowel, self.rate) * level,
        ]
    }

    fn whisper(&mut self, b: &Block) -> f32 {
        let level = self.whisper_level.run(b.whisper, b.fast, b.slow);
        let flutter = 0.5 + 0.5 * sine(self.choir[0].osc[0].phase * 0.5);
        let breath = self.rng.bipolar() * flutter * level;
        let [low, high] = &mut self.whisper;
        low.run(breath, lerp(700.0, 1300.0, b.vowel), 5.0, self.rate)
            .band
            + high.run(breath, 3100.0, 6.0, self.rate).band * 0.5
    }

    fn plucks(&mut self) -> [f32; 2] {
        let mut out = [0.0; 2];
        for pluck in &mut self.plucks {
            let x = pluck.run(self.rate);
            out[0] += x * (1.0 - pluck.note.pan).min(1.0);
            out[1] += x * (1.0 + pluck.note.pan).min(1.0);
        }
        out
    }

    fn riser(&mut self) -> f32 {
        if !self.riser.live() {
            return 0.0;
        }
        let env = self.riser.run(coef(0.6, self.rate));
        let hz = lerp(5200.0, 400.0, env);
        self.riser_filter
            .run(self.rng.bipolar(), hz, 4.0, self.rate)
            .band
            * (1.0 - env)
            * env
            * 0.9
    }

    fn chord(&mut self, b: &Block) -> (f32, f32) {
        if !self.granted {
            return (0.0, 0.0);
        }
        let level = self.grant_level.run(1.0, coef(1.5, self.rate), b.slow);
        let mut x = 0.0;
        for (osc, n) in self.grant.iter_mut().zip(GRANT) {
            x += saw(osc.step(ROOT * semitones(n), self.rate));
        }
        let cut = 200.0 + 5000.0 * level * level;
        let x = self.grant_filter.run(x * 0.2, cut, 0.9, self.rate).low;
        (x * level * 0.8, level)
    }

    fn tear(&mut self, b: &Block, x: f32) -> f32 {
        if !b.flooded {
            self.recut = 0;
            return x;
        }
        if self.recut == 0 {
            let slice = (self.rate * (0.015 + 0.05 * self.rng.unit())) as usize;
            self.stutter.cut(slice);
            self.recut = slice as u32 * 3;
        }
        self.recut -= 1;
        self.stutter.run(x)
    }

    fn gain(&mut self, b: &Block) -> f32 {
        if self.fading && self.fade_wait == 0 {
            self.fade.run(0.0, b.fast, coef(3.0, self.rate));
        } else {
            self.fade_wait = self.fade_wait.saturating_sub(1);
            self.fade.run(1.0, coef(0.7, self.rate), b.fast);
        }
        self.hush.run(b.hush, b.snap, b.snap) * self.fade.value * self.volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Blackwall;

    const RATE: f32 = 48000.0;
    const FRAME: usize = (RATE / FPS) as usize;

    fn energy(buf: &[f32]) -> f32 {
        (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
    }

    fn play(e: &mut Engine, mood: Mood, frames: u64) -> Vec<f32> {
        let mut out = Vec::new();
        for i in 0..frames {
            e.sync(Mood {
                frame: mood.frame + i,
                ..mood
            });
            let mut buf = vec![0.0; FRAME * 2];
            buf.chunks_mut(1000).for_each(|chunk| e.render(chunk));
            out.extend(buf);
        }
        out
    }

    fn warm() -> (Engine, Mood) {
        let mut e = Engine::new(RATE, 1.0);
        play(&mut e, Mood::default(), 32);
        (
            e,
            Mood {
                frame: 32,
                ..Mood::default()
            },
        )
    }

    #[test]
    fn two_minutes_of_the_scene_stay_finite_and_unclipped() {
        let mut wall = Blackwall::new(0);
        let mut e = Engine::new(RATE, 1.0);
        for tick in 0..8 * 120 {
            wall.render(tick, 80, 24);
            let out = play(&mut e, wall.mood(tick), 1);
            assert!(out.iter().all(|x| x.abs() <= 1.0), "tick {tick}");
        }
    }

    #[test]
    fn a_surge_goes_silent_then_slams() {
        let (mut e, mut mood) = warm();
        let bed = energy(&play(&mut e, mood, 8));
        mood.frame += 8;
        let dark = play(
            &mut e,
            Mood {
                surge: Surge::Dark,
                ..mood
            },
            1,
        );
        mood.frame += 1;
        let slam = energy(&play(
            &mut e,
            Mood {
                surge: Surge::Static,
                ..mood
            },
            3,
        ));
        assert!(
            energy(&dark[dark.len() / 2..]) < 1e-3,
            "the blank frame is audible"
        );
        assert!(slam > bed * 1.2, "static {slam} vs bed {bed}");
    }

    #[test]
    fn open_eyes_whisper_from_their_side() {
        let (mut e, mood) = warm();
        let out = play(
            &mut e,
            Mood {
                eyes: Some(0.0),
                ..mood
            },
            16,
        );
        let side = |c: usize| energy(&out.iter().skip(c).step_by(2).copied().collect::<Vec<_>>());
        assert!(
            side(0) > side(1) * 1.05,
            "left {} right {}",
            side(0),
            side(1)
        );
    }

    #[test]
    fn every_cue_changes_the_sound() {
        for cue in [
            Cue::Key,
            Cue::Erase,
            Cue::Nav,
            Cue::Submit,
            Cue::Scan(true),
            Cue::Fail,
            Cue::Grant,
            Cue::Cancel,
        ] {
            let (mut with, mood) = warm();
            let (mut without, _) = warm();
            with.cue(cue);
            let (a, b) = (play(&mut with, mood, 4), play(&mut without, mood, 4));
            let diff: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
            assert!(energy(&diff) > 0.01, "{cue:?} is inaudible");
        }
    }

    #[test]
    fn a_grant_rings_and_still_ends_inside_the_exit_budget() {
        let (mut e, mood) = warm();
        e.cue(Cue::Grant);
        e.cue(Cue::Fade);
        assert!(energy(&play(&mut e, mood, 3)) > 0.05);
        assert!(!e.finished());
        play(
            &mut e,
            Mood {
                frame: mood.frame + 3,
                ..mood
            },
            5,
        );
        assert!(e.finished(), "the login would wait on the fade");
    }

    #[test]
    #[ignore = "writes a raw f32le stereo preview to $TTYCANVAS_PREVIEW"]
    fn preview() {
        let path = std::env::var("TTYCANVAS_PREVIEW").expect("TTYCANVAS_PREVIEW names the file");
        let mut wall = Blackwall::new(8 * 45 * 2);
        let mut e = Engine::new(RATE, 0.4);
        let mut bytes = Vec::new();
        let script = [
            (240, Cue::Key),
            (242, Cue::Key),
            (245, Cue::Key),
            (249, Cue::Erase),
            (252, Cue::Submit),
            (253, Cue::Scan(true)),
            (268, Cue::Fail),
            (700, Cue::Grant),
            (704, Cue::Fade),
        ];
        for tick in 0..8 * 90 {
            for (_, cue) in script.iter().filter(|(at, _)| *at == tick) {
                e.cue(*cue);
            }
            wall.render(tick, 120, 40);
            for x in play(&mut e, wall.mood(tick), 1) {
                bytes.extend(x.to_le_bytes());
            }
        }
        std::fs::write(path, bytes).expect("preview written");
    }
}
