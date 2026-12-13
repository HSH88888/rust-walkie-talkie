// SPDX-License-Identifier: MIT
//! 16 kHz 16-bit mono PCM <-> 4-bit IMA ADPCM (DVI4), self-contained.
//!
//! One 20 ms frame carries 320 samples.  The frame keeps the predictor/index
//! state in its 4-byte header, so a lost frame cannot poison the decoder for
//! longer than the frame itself (8 KB/s on the wire, 164 bytes per frame).

/// Samples in one 20 ms frame at 16 kHz.
pub const SAMPLES_PER_FRAME: usize = 320;
/// ADPCM bytes that follow the 4-byte header (2 samples per byte).
pub const NIBBLE_BYTES: usize = SAMPLES_PER_FRAME / 2;
/// Full encoded frame: 4-byte header + nibbles.
pub const FRAME_BYTES: usize = 4 + NIBBLE_BYTES;

const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

const INDEX_TABLE: [i8; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// Encoder state.  Keep one instance for the whole call so the step size
/// tracks the signal continuously.
#[derive(Clone, Copy, Debug)]
pub struct AdpcmEncoder {
    predictor: i32,
    index: i32,
}

impl Default for AdpcmEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl AdpcmEncoder {
    pub fn new() -> Self {
        AdpcmEncoder {
            predictor: 0,
            index: 0,
        }
    }

    /// Encode exactly [`SAMPLES_PER_FRAME`] samples into one wire frame.
    pub fn encode_frame(&mut self, pcm: &[i16]) -> [u8; FRAME_BYTES] {
        assert_eq!(pcm.len(), SAMPLES_PER_FRAME, "frame must be 320 samples");
        let mut out = [0u8; FRAME_BYTES];
        out[0..2].copy_from_slice(&(self.predictor as i16).to_le_bytes());
        out[2] = self.index as u8;
        out[3] = 0;
        for i in 0..NIBBLE_BYTES {
            let a = self.encode_nibble(pcm[i * 2]);
            let b = self.encode_nibble(pcm[i * 2 + 1]);
            out[4 + i] = (a << 4) | b;
        }
        out
    }

    fn encode_nibble(&mut self, sample: i16) -> u8 {
        let step = STEP_TABLE[self.index as usize];
        let mut diff = sample as i32 - self.predictor;
        let mut code: u8 = 0;
        if diff < 0 {
            code = 8;
            diff = -diff;
        }
        let mut vpdiff = step >> 3;
        if diff >= step {
            code |= 4;
            diff -= step;
            vpdiff += step;
        }
        if diff >= step >> 1 {
            code |= 2;
            diff -= step >> 1;
            vpdiff += step >> 1;
        }
        if diff >= step >> 2 {
            code |= 1;
            vpdiff += step >> 2;
        }
        if code & 8 != 0 {
            self.predictor -= vpdiff;
        } else {
            self.predictor += vpdiff;
        }
        if self.predictor > 32767 {
            self.predictor = 32767;
        } else if self.predictor < -32768 {
            self.predictor = -32768;
        }
        self.index += INDEX_TABLE[(code & 0x0f) as usize] as i32;
        if self.index < 0 {
            self.index = 0;
        } else if self.index > 88 {
            self.index = 88;
        }
        code & 0x0f
    }

    pub fn reset(&mut self) {
        self.predictor = 0;
        self.index = 0;
    }
}

/// Decoder state.
#[derive(Clone, Copy, Debug)]
pub struct AdpcmDecoder {
    predictor: i32,
    index: i32,
}

impl Default for AdpcmDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl AdpcmDecoder {
    pub fn new() -> Self {
        AdpcmDecoder {
            predictor: 0,
            index: 0,
        }
    }

    /// Decode one wire frame into exactly [`SAMPLES_PER_FRAME`] samples.
    pub fn decode_frame(&mut self, frame: &[u8], out: &mut [i16]) {
        assert_eq!(frame.len(), FRAME_BYTES, "bad frame length");
        assert_eq!(out.len(), SAMPLES_PER_FRAME, "bad pcm length");
        self.predictor = i16::from_le_bytes([frame[0], frame[1]]) as i32;
        self.index = (frame[2] as i32).clamp(0, 88);
        for i in 0..NIBBLE_BYTES {
            let byte = frame[4 + i];
            out[i * 2] = self.decode_nibble(byte >> 4) as i16;
            out[i * 2 + 1] = self.decode_nibble(byte & 0x0f) as i16;
        }
    }

    fn decode_nibble(&mut self, code: u8) -> i32 {
        let step = STEP_TABLE[self.index as usize];
        let mut vpdiff = step >> 3;
        if code & 4 != 0 {
            vpdiff += step;
        }
        if code & 2 != 0 {
            vpdiff += step >> 1;
        }
        if code & 1 != 0 {
            vpdiff += step >> 2;
        }
        if code & 8 != 0 {
            self.predictor -= vpdiff;
        } else {
            self.predictor += vpdiff;
        }
        if self.predictor > 32767 {
            self.predictor = 32767;
        } else if self.predictor < -32768 {
            self.predictor = -32768;
        }
        self.index += INDEX_TABLE[code as usize] as i32;
        if self.index < 0 {
            self.index = 0;
        } else if self.index > 88 {
            self.index = 88;
        }
        self.predictor
    }

    pub fn reset(&mut self) {
        self.predictor = 0;
        self.index = 0;
    }
}

/// Root-mean-square level of a PCM block, normalised to 0.0..=1.0.
pub fn level(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let mut sum: f64 = 0.0;
    for &s in pcm {
        let v = s as f64 / 32768.0;
        sum += v * v;
    }
    let rms = (sum / pcm.len() as f64).sqrt();
    (rms * 3.0).min(1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, phase: f32, n: usize) -> Vec<i16> {
        (0..n)
            .map(|i| {
                let t = (phase + i as f32) / 16_000.0;
                ((t * freq * std::f32::consts::TAU).sin() * 12000.0) as i16
            })
            .collect()
    }

    fn snr_db(orig: &[i16], dec: &[i16]) -> f32 {
        let mut sig = 0f64;
        let mut err = 0f64;
        for i in 0..orig.len() {
            let o = orig[i] as f64;
            let d = dec[i] as f64;
            sig += o * o;
            err += (o - d) * (o - d);
        }
        if err == 0.0 {
            return 99.0;
        }
        10.0 * (sig / err).log10() as f32
    }

    #[test]
    fn frame_size_is_8kb_per_second() {
        assert_eq!(FRAME_BYTES, 164);
        // 50 frames per second, 164 bytes each
        assert_eq!(FRAME_BYTES * 50, 8200);
        assert!(FRAME_BYTES * 50 <= 8_200, "{} bytes/s", FRAME_BYTES * 50);
    }

    #[test]
    fn round_trip_sine_is_recognisable() {
        let mut enc = AdpcmEncoder::new();
        let mut dec = AdpcmDecoder::new();
        let mut worst = 99.0f32;
        for blk in 0..50 {
            let pcm = sine(440.0, (blk * SAMPLES_PER_FRAME) as f32, SAMPLES_PER_FRAME);
            let frame = enc.encode_frame(&pcm);
            let mut out = vec![0i16; SAMPLES_PER_FRAME];
            dec.decode_frame(&frame, &mut out);
            let snr = snr_db(&pcm, &out);
            if snr < worst {
                worst = snr;
            }
        }
        assert!(worst > 15.0, "ADPCM SNR too low: {worst} dB");
    }

    #[test]
    fn round_trip_silence_and_full_scale() {
        let mut enc = AdpcmEncoder::new();
        let mut dec = AdpcmDecoder::new();
        let silence = vec![0i16; SAMPLES_PER_FRAME];
        let frame = enc.encode_frame(&silence);
        let mut out = vec![1i16; SAMPLES_PER_FRAME];
        dec.decode_frame(&frame, &mut out);
        assert!(out.iter().all(|&s| s.abs() < 64), "silence not silent: {:?}", &out[..8]);

        let loud: Vec<i16> = (0..SAMPLES_PER_FRAME)
            .map(|i| if i % 2 == 0 { 32767 } else { -32768 })
            .collect();
        let frame = enc.encode_frame(&loud);
        let mut out = vec![0i16; SAMPLES_PER_FRAME];
        dec.decode_frame(&frame, &mut out);
        assert!(out.iter().any(|&s| (s as i32).abs() > 20000));
    }

    #[test]
    fn reset_clears_state() {
        let mut enc = AdpcmEncoder::new();
        let _ = enc.encode_frame(&sine(1000.0, 0.0, SAMPLES_PER_FRAME));
        enc.reset();
        let frame = enc.encode_frame(&vec![0i16; SAMPLES_PER_FRAME]);
        assert_eq!(&frame[0..3], &[0u8, 0, 0]);
    }

    #[test]
    fn level_meter() {
        assert_eq!(level(&[]), 0.0);
        assert!(level(&[0i16; 320]) < 0.01);
        let loud = vec![20000i16; 320];
        assert!(level(&loud) > 0.5);
    }
}
