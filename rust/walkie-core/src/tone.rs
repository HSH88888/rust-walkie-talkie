// SPDX-License-Identifier: MIT
//! Call tones (440/880 Hz) generated straight into the playback ring.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToneKind {
    /// Incoming call: 440 Hz, 880 Hz alternating with gaps.
    Incoming,
    /// Outgoing call: 440 Hz ringback, long gaps.
    Ringback,
    /// Short attention beep (pick-up, hang-up).
    Beep,
    /// Repeating error/refused double beep.
    Error,
}

#[derive(Clone, Copy, Debug)]
struct Segment {
    ms: u32,
    freq: f32,
    gain: f32,
}

const INCOMING: [Segment; 6] = [
    Segment { ms: 400, freq: 440.0, gain: 0.22 },
    Segment { ms: 200, freq: 0.0, gain: 0.0 },
    Segment { ms: 400, freq: 880.0, gain: 0.22 },
    Segment { ms: 200, freq: 0.0, gain: 0.0 },
    Segment { ms: 400, freq: 660.0, gain: 0.22 },
    Segment { ms: 400, freq: 0.0, gain: 0.0 },
];

const RINGBACK: [Segment; 4] = [
    Segment { ms: 900, freq: 440.0, gain: 0.14 },
    Segment { ms: 300, freq: 0.0, gain: 0.0 },
    Segment { ms: 900, freq: 440.0, gain: 0.14 },
    Segment { ms: 1900, freq: 0.0, gain: 0.0 },
];

const BEEP: [Segment; 2] = [
    Segment { ms: 120, freq: 880.0, gain: 0.18 },
    Segment { ms: 180, freq: 0.0, gain: 0.0 },
];

const ERROR: [Segment; 4] = [
    Segment { ms: 160, freq: 300.0, gain: 0.2 },
    Segment { ms: 120, freq: 0.0, gain: 0.0 },
    Segment { ms: 160, freq: 300.0, gain: 0.2 },
    Segment { ms: 600, freq: 0.0, gain: 0.0 },
];

pub struct Tone {
    rate: u32,
    phase: f64,
    kind: ToneKind,
    elapsed_ms: f64,
    finished: bool,
}

impl Tone {
    pub fn new(rate: u32, kind: ToneKind) -> Tone {
        Tone {
            rate,
            phase: 0.0,
            kind,
            elapsed_ms: 0.0,
            finished: false,
        }
    }

    fn segments(&self) -> &'static [Segment] {
        match self.kind {
            ToneKind::Incoming => &INCOMING,
            ToneKind::Ringback => &RINGBACK,
            ToneKind::Beep => &BEEP,
            ToneKind::Error => &ERROR,
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Fill `out` with `out.len()` samples continuing the pattern.
    pub fn fill(&mut self, out: &mut [i16]) {
        if self.finished {
            for s in out.iter_mut() {
                *s = 0;
            }
            return;
        }
        let segs = self.segments();
        let cycle: u32 = segs.iter().map(|s| s.ms).sum();
        let oneshot = self.kind == ToneKind::Beep || self.kind == ToneKind::Error;
        let ms_per_sample = 1000.0 / self.rate as f64;
        for s in out.iter_mut() {
            if oneshot && self.elapsed_ms >= cycle as f64 {
                self.finished = true;
                *s = 0;
                continue;
            }
            let t = (self.elapsed_ms as u32) % cycle;
            let mut start = 0u32;
            let mut seg = segs[0];
            for cand in segs {
                if t < start + cand.ms {
                    seg = *cand;
                    break;
                }
                start += cand.ms;
            }
            if seg.freq <= 0.0 {
                *s = 0;
            } else {
                let v = (self.phase * std::f64::consts::TAU).sin() * seg.gain as f64;
                *s = (v * 32767.0) as i16;
                self.phase += seg.freq as f64 / self.rate as f64;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
            }
            self.elapsed_ms += ms_per_sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_tone_is_audible_and_bounded() {
        let mut tone = Tone::new(16_000, ToneKind::Incoming);
        let mut buf = vec![0i16; 320];
        let mut peak = 0i16;
        for _ in 0..100 {
            tone.fill(&mut buf);
            for &s in &buf {
                peak = peak.max(s.abs());
            }
        }
        assert!(peak > 3000, "tone too quiet: {peak}");
        assert!(peak < 12000, "tone too loud: {peak}");
    }

    #[test]
    fn beep_finishes() {
        let mut tone = Tone::new(16_000, ToneKind::Beep);
        let mut buf = vec![0i16; 160];
        for _ in 0..40 {
            tone.fill(&mut buf);
        }
        assert!(tone.finished());
        tone.fill(&mut buf);
        assert!(buf.iter().all(|&s| s == 0));
    }

    #[test]
    fn ringback_has_silence_gaps() {
        let mut tone = Tone::new(16_000, ToneKind::Ringback);
        let mut buf = vec![0i16; 160];
        let mut loud = 0usize;
        let mut quiet = 0usize;
        for _ in 0..400 {
            tone.fill(&mut buf);
            if buf.iter().any(|&s| s != 0) {
                loud += 1;
            } else {
                quiet += 1;
            }
        }
        assert!(loud > 20, "no ringback tone");
        assert!(quiet > 25, "no gaps between rings");
    }
}
