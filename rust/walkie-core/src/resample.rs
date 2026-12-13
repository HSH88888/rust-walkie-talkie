// SPDX-License-Identifier: MIT
//! Linear-interpolation resampler, used only if the device hands us an AAudio
//! stream that is not already 16 kHz.

pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
    from: u32,
    to: u32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Resampler {
        let step = if to == 0 { 1.0 } else { from as f64 / to as f64 };
        Resampler {
            step,
            pos: 0.0,
            last: 0.0,
            from,
            to,
        }
    }

    pub fn passthrough(&self) -> bool {
        self.from == self.to
    }

    /// Resample `input` into `out`, keeping interpolation state across calls.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough() {
            out.extend_from_slice(input);
            return;
        }
        let mut pos = self.pos;
        let last = self.last;
        while pos < input.len() as f64 {
            let i = pos.floor() as usize;
            let frac = (pos - i as f64) as f32;
            let a = if i == 0 { last } else { input[i - 1] };
            let b = input[i.min(input.len() - 1)];
            out.push(a + (b - a) * frac);
            pos += self.step;
        }
        pos -= input.len() as f64;
        if pos < 0.0 {
            pos = 0.0;
        }
        self.pos = pos;
        self.last = *input.last().unwrap_or(&last);
    }

    pub fn process_i16(&mut self, input: &[i16], out: &mut Vec<i16>) {
        if self.passthrough() {
            out.extend_from_slice(input);
            return;
        }
        let mut tmp = Vec::with_capacity(input.len());
        for &s in input {
            tmp.push(s as f32 / 32768.0);
        }
        let mut fs = Vec::with_capacity(input.len() * 2);
        self.process(&tmp, &mut fs);
        for v in fs {
            out.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_keeps_samples() {
        let mut rs = Resampler::new(16_000, 16_000);
        let input: Vec<i16> = (0..320).collect();
        let mut out = Vec::new();
        rs.process_i16(&input, &mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn upsample_doubles_length() {
        let mut rs = Resampler::new(8_000, 16_000);
        let input: Vec<i16> = (0..1000).map(|i| (i % 200) as i16).collect();
        let mut out = Vec::new();
        rs.process_i16(&input, &mut out);
        assert!(out.len() >= 1990 && out.len() <= 2001, "len {}", out.len());
    }

    #[test]
    fn downsample_halves_length() {
        let mut rs = Resampler::new(48_000, 16_000);
        let input: Vec<i16> = (0..4800).map(|i| ((i * 7) % 300) as i16).collect();
        let mut out = Vec::new();
        rs.process_i16(&input, &mut out);
        assert!(out.len() >= 1590 && out.len() <= 1610, "len {}", out.len());
    }
}
