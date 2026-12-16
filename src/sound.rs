//! Turning files into sound: decoding, changing the rate, and changing the speed.
//! Everything after the decoder is 44.1 kHz stereo, which is all a Kindle will play.

use std::io::ErrorKind;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::units::{Time, Timestamp};

pub const RATE: u32 = 44_100;
/// Anything outside this is a damaged file, and making 44.1 kHz of it could fill the memory.
const RATES: std::ops::RangeInclusive<u32> = 4_000..=384_000;
pub type Frame = [f32; 2];

pub struct Decoder {
    format: Box<dyn FormatReader>,
    dec: Box<dyn AudioDecoder>,
    track: u32,
    rate: u32,
    skip: u64,
    res: Resample,
}

/// Marks a file in a format that has no decoder here.
pub const UNKNOWN: &str = "This Kindle can't play that kind of file.";

impl Decoder {
    pub fn open(src: Box<dyn MediaSource>, ext: &str) -> Result<Decoder, String> {
        let mss = MediaSourceStream::new(src, Default::default());
        let mut hint = Hint::new();
        hint.with_extension(ext);
        let format =
            symphonia::default::get_probe().probe(&hint, mss, Default::default(), Default::default()).map_err(say)?;
        // Books often carry their cover as a second track.
        let (track, rate, dec) = format
            .tracks()
            .iter()
            .find_map(|t| {
                let p = t.codec_params.as_ref()?.audio()?;
                let d = symphonia::default::get_codecs().make_audio_decoder(p, &AudioDecoderOptions::default()).ok()?;
                Some((t.id, p.sample_rate.filter(|r| RATES.contains(r))?, d))
            })
            .ok_or(UNKNOWN)?;
        Ok(Decoder { format, dec, track, rate, skip: 0, res: Resample::new(rate) })
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let time = Time::try_from_secs_f64(secs.max(0.0)).ok_or("That's past the end.")?;
        let to = SeekTo::Time { time, track_id: Some(self.track) };
        // Coarse: the exact way reads an MP3 from the beginning, over Wi-Fi.
        let got = self.format.seek(SeekMode::Coarse, to).map_err(say)?;
        self.dec.reset();
        self.res = Resample::new(self.rate);
        let tb = self.format.tracks().iter().find(|t| t.id == self.track).and_then(|t| t.time_base);
        let early = got.required_ts.get().saturating_sub(got.actual_ts.get()).max(0);
        self.skip =
            tb.map_or(0, |tb| (tb.calc_time_saturating(Timestamp::new(early)).as_secs_f64() * self.rate as f64) as u64);
        Ok(())
    }

    /// The next stretch of sound, or `None` at the end.
    pub fn next(&mut self) -> Result<Option<Vec<Frame>>, String> {
        let mut broken = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(say(e)),
            };
            if packet.track_id != self.track {
                continue;
            }
            let buf = match self.dec.decode(&packet) {
                Ok(b) => b,
                // A damaged spot is stepped over, but not for ever.
                Err(Error::DecodeError(_)) if broken < 200 => {
                    broken += 1;
                    continue;
                }
                Err(Error::DecodeError(_)) => return Err("This file is damaged.".into()),
                Err(e) => return Err(say(e)),
            };
            let (rate, ch) = (buf.spec().rate(), buf.spec().channels().count().max(1));
            // Some AAC files only say their real rate once decoding has begun.
            if !RATES.contains(&rate) {
                return Err(UNKNOWN.into());
            }
            if rate != self.rate {
                self.rate = rate;
                self.res = Resample::new(rate);
            }
            let mut s: Vec<f32> = Vec::new();
            buf.copy_to_vec_interleaved(&mut s);
            let mut out: Vec<Frame> = s
                .chunks_exact(ch)
                .map(|c| match ch {
                    1 => [c[0], c[0]],
                    2 => [c[0], c[1]],
                    // Front left and right, with the centre (where speech is) in both.
                    _ => [c[0] * 0.6 + c[2] * 0.4, c[1] * 0.6 + c[2] * 0.4],
                })
                .collect();
            if self.skip > 0 {
                let n = (self.skip as usize).min(out.len());
                out.drain(..n);
                self.skip -= n as u64;
            }
            if !out.is_empty() {
                return Ok(Some(self.res.run(out)));
            }
        }
    }
}

fn say(e: Error) -> String {
    match e {
        Error::Unsupported(_) => UNKNOWN.into(),
        Error::IoError(e) if e.kind() == ErrorKind::UnexpectedEof => UNKNOWN.into(),
        Error::IoError(e) => e.to_string(),
        _ => "This file is damaged.".into(),
    }
}

const TAPS: usize = 32;

/// Windowed-sinc conversion to 44.1 kHz, by an exact ratio so that it never drifts.
pub struct Resample {
    up: usize,
    down: usize,
    /// `up` filters of `TAPS` weights.
    table: Vec<f32>,
    hist: Vec<Frame>,
    phase: usize,
}

impl Resample {
    pub fn new(rate: u32) -> Self {
        let (mut a, mut b) = (rate.max(1), RATE);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let (up, down) = ((RATE / a) as usize, (rate.max(1) / a) as usize);
        let mut table = Vec::new();
        if up != down {
            // Going down, everything above the new limit has to go.
            let cut = (up as f64 / down as f64).min(1.0) * 0.95;
            table.reserve(up * TAPS);
            for p in 0..up {
                let row = table.len();
                let mut sum = 0.0;
                for t in 0..TAPS {
                    let x = t as f64 - (TAPS / 2 - 1) as f64 - p as f64 / up as f64;
                    let px = std::f64::consts::PI * x;
                    let sinc = if x.abs() < 1e-9 { cut } else { (px * cut).sin() / px };
                    let w = 0.42 + 0.5 * (px / (TAPS / 2) as f64).cos() + 0.08 * (2.0 * px / (TAPS / 2) as f64).cos();
                    let v = if x.abs() >= (TAPS / 2) as f64 { 0.0 } else { sinc * w };
                    sum += v;
                    table.push(v as f32);
                }
                table[row..].iter_mut().for_each(|v| *v /= sum as f32);
            }
        }
        Resample { up, down, table, hist: vec![[0.0; 2]; TAPS / 2 - 1], phase: 0 }
    }

    pub fn run(&mut self, input: Vec<Frame>) -> Vec<Frame> {
        if self.up == self.down {
            return input;
        }
        self.hist.extend(input);
        let mut out = Vec::with_capacity(self.hist.len() * self.up / self.down + 2);
        let mut at = 0;
        while at + TAPS <= self.hist.len() {
            let w = &self.table[self.phase * TAPS..][..TAPS];
            let mut s = [0.0f32; 2];
            for (f, k) in self.hist[at..at + TAPS].iter().zip(w) {
                s[0] += f[0] * k;
                s[1] += f[1] * k;
            }
            out.push(s);
            self.phase += self.down;
            at += self.phase / self.up;
            self.phase %= self.up;
        }
        self.hist.drain(..at.min(self.hist.len()));
        out
    }
}

const SEQ: usize = 1764;
const LAP: usize = 352;
const LOOK: usize = 660;

/// Changes speed without changing pitch: short pieces are laid over each other where they
/// match best.
pub struct Stretch {
    pub speed: f32,
    buf: Vec<Frame>,
    tail: Vec<Frame>,
    carry: f64,
}

impl Stretch {
    pub fn new(speed: f32) -> Self {
        Stretch { speed, buf: Vec::new(), tail: Vec::new(), carry: 0.0 }
    }

    pub fn run(&mut self, input: Vec<Frame>) -> Vec<Frame> {
        if (self.speed - 1.0).abs() < 0.001 {
            return input;
        }
        self.buf.extend(input);
        let mut out = Vec::new();
        let mut at = 0;
        let step = self.speed as f64 * (SEQ - LAP) as f64;
        while at + (SEQ + LOOK).max(step as usize + 1) <= self.buf.len() {
            let b = &self.buf[at..];
            let off = if self.tail.is_empty() { 0 } else { best(&self.tail, b) };
            for i in 0..LAP {
                let k = i as f32 / LAP as f32;
                let new = b[off + i];
                let old = self.tail.get(i).copied().unwrap_or(new);
                out.push([old[0] * (1.0 - k) + new[0] * k, old[1] * (1.0 - k) + new[1] * k]);
            }
            out.extend(&b[off + LAP..off + SEQ - LAP]);
            self.tail = b[off + SEQ - LAP..off + SEQ].to_vec();
            self.carry += step;
            at += self.carry as usize;
            self.carry = self.carry.fract();
        }
        self.buf.drain(..at.min(self.buf.len()));
        out
    }
}

/// Where in `b` the sound is most like `tail`. Coarse steps first, then close in: the full
/// search is too slow for the oldest Kindles.
fn best(tail: &[Frame], b: &[Frame]) -> usize {
    let score = |off: usize| {
        let (mut dot, mut pow) = (0.0f32, 1e-6f32);
        for i in (0..LAP).step_by(4) {
            let (x, y) = (tail[i][0] + tail[i][1], b[off + i][0] + b[off + i][1]);
            dot += x * y;
            pow += y * y;
        }
        dot / pow.sqrt()
    };
    let top = |r: &mut dyn Iterator<Item = usize>| {
        r.map(|o| (o, score(o))).fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a }).0
    };
    let near = top(&mut (0..=LOOK).step_by(8));
    top(&mut (near.saturating_sub(7)..=(near + 7).min(LOOK)))
}
