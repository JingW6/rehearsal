//! Who spoke when: a recording's segments grouped by voice, on this machine.
//!
//! A segment's voice is described by the average shape of its spectrum (twelve mel
//! cepstral coefficients) and its pitch, over the frames loud enough to be speech.
//! Segments are grouped while their voices are closer than a set distance, measured in
//! the recording's own spread of those features. It is a simple split: it tells apart
//! voices that differ in pitch and timbre, such as a low and a high voice, but two alike
//! voices can share a label, and one voice can be given two. The labels stay "speaker 1",
//! "speaker 2"… until you say who they are, and you can give two labels one name.

use super::Turn;
use super::mel::{filters, power};
use super::whisper::Segment;

const RATE: f64 = 16_000.0;
/// 25 ms frames every 20 ms.
const FRAME: usize = 400;
const HOP: usize = 320;
const NFFT: usize = 512;
const BANDS: usize = 40;
const CEPS: usize = 12;
const DIMS: usize = CEPS + 1;
const PITCH: usize = CEPS;
/// Pitch counts for this many cepstral coefficients.
const PITCH_WEIGHT: f64 = 2.0;
/// Frames this much quieter than the loud ones (in natural-log power, about 35 dB) are
/// not speech.
const QUIET: f32 = 8.0;
/// A segment with fewer speech frames than this (0.8 s) is too short to judge alone; it
/// joins the nearest voice afterwards.
const STEADY: usize = 40;
/// Voices closer than this, in the recording's own spread, are one voice.
pub const SAME_VOICE: f64 = 0.55;

/// The segments as turns: each grouped by voice, with neighbouring segments of one voice
/// joined.
pub fn turns(pcm: &[f32], segments: &[Segment]) -> Vec<Turn> {
    let who = speakers(pcm, segments);
    let mut out: Vec<Turn> = Vec::new();
    for (s, speaker) in segments.iter().zip(who) {
        match out.last_mut() {
            Some(t) if t.speaker == speaker => {
                t.end_ms = s.end_ms;
                t.text.push(' ');
                t.text.push_str(&s.text);
            }
            _ => out.push(Turn {
                speaker,
                start_ms: s.start_ms,
                end_ms: s.end_ms,
                text: s.text.clone(),
            }),
        }
    }
    out
}

/// Which voice says each segment: 1, 2, … in the order they first speak.
pub fn speakers(pcm: &[f32], segments: &[Segment]) -> Vec<u32> {
    let analysis = Analysis::new();
    let frames: Vec<Vec<Frame>> = segments.iter().map(|s| analysis.frames(pcm, s)).collect();
    let mut loud: Vec<f32> = frames.iter().flatten().map(|f| f.energy).collect();
    if loud.is_empty() {
        return vec![1; segments.len()];
    }
    loud.sort_by(f32::total_cmp);
    let gate = loud[(loud.len() - 1) * 95 / 100] - QUIET;
    let kept: Vec<Vec<[f32; DIMS]>> = frames
        .iter()
        .map(|fs| {
            fs.iter()
                .filter(|f| f.energy >= gate)
                .map(|f| {
                    let mut v = f.features;
                    v[PITCH] = analysis.pitch(pcm, f.at).unwrap_or(f32::NAN);
                    v
                })
                .collect()
        })
        .collect();
    let spread = spread(kept.iter().flatten());
    let voices: Vec<Group> = kept
        .iter()
        .enumerate()
        .map(|(i, fs)| Group::of(i, fs))
        .collect();

    // Group the segments long enough to judge, closest first.
    let mut groups: Vec<Group> = voices
        .iter()
        .filter(|g| g.frames >= STEADY)
        .cloned()
        .collect();
    if groups.is_empty() {
        groups = voices.iter().filter(|g| g.frames > 0).cloned().collect();
    }
    let n = groups.len();
    let mut dist = vec![vec![f64::INFINITY; n]; n];
    for i in 0..n {
        for j in i + 1..n {
            dist[i][j] = groups[i].distance(&groups[j], &spread);
        }
    }
    let mut alive = vec![true; n];
    loop {
        let mut best = (f64::INFINITY, 0, 0);
        for i in (0..n).filter(|i| alive[*i]) {
            for j in (i + 1..n).filter(|j| alive[*j]) {
                if dist[i][j] < best.0 {
                    best = (dist[i][j], i, j);
                }
            }
        }
        let (d, i, j) = best;
        if d >= SAME_VOICE {
            break;
        }
        let taken = std::mem::take(&mut groups[j].members);
        let other = groups[j].clone();
        groups[i].absorb(&other, taken);
        alive[j] = false;
        for k in (0..n).filter(|k| alive[*k] && *k != i) {
            let d = groups[i].distance(&groups[k], &spread);
            let (a, b) = if k < i { (k, i) } else { (i, k) };
            dist[a][b] = d;
        }
    }
    let groups: Vec<Group> = groups
        .into_iter()
        .zip(alive)
        .filter_map(|(g, a)| a.then_some(g))
        .collect();

    // Each segment's group; a short one joins the nearest, a silent one its neighbour's.
    let mut group_of: Vec<Option<usize>> = vec![None; segments.len()];
    for (g, group) in groups.iter().enumerate() {
        for m in &group.members {
            group_of[*m] = Some(g);
        }
    }
    for (i, voice) in voices.iter().enumerate() {
        if group_of[i].is_none() && voice.frames > 0 && !groups.is_empty() {
            group_of[i] = (0..groups.len()).min_by(|a, b| {
                voice
                    .distance(&groups[*a], &spread)
                    .total_cmp(&voice.distance(&groups[*b], &spread))
            });
        }
    }
    for i in 0..group_of.len() {
        if group_of[i].is_none() {
            group_of[i] = group_of[..i]
                .iter()
                .rev()
                .chain(group_of[i + 1..].iter())
                .find_map(|g| *g);
        }
    }
    // Number the voices as they first speak.
    let mut order: Vec<usize> = Vec::new();
    group_of
        .iter()
        .map(|g| {
            let g = g.unwrap_or(usize::MAX);
            let at = order.iter().position(|o| *o == g).unwrap_or_else(|| {
                order.push(g);
                order.len() - 1
            });
            at as u32 + 1
        })
        .collect()
}

/// A frame's loudness and its voice features, pitch left for later.
struct Frame {
    at: usize,
    energy: f32,
    features: [f32; DIMS],
}

struct Analysis {
    window: Vec<f32>,
    filters: Vec<f32>,
    dct: Vec<[f32; BANDS]>,
}

impl Analysis {
    fn new() -> Analysis {
        let window = (0..FRAME)
            .map(|i| {
                let x = 2.0 * std::f64::consts::PI * i as f64 / FRAME as f64;
                (0.5 * (1.0 - x.cos())) as f32
            })
            .collect();
        let dct = (1..=CEPS)
            .map(|k| {
                let mut row = [0f32; BANDS];
                for (n, v) in row.iter_mut().enumerate() {
                    let x = std::f64::consts::PI * k as f64 * (n as f64 + 0.5) / BANDS as f64;
                    *v = ((2.0 / BANDS as f64).sqrt() * x.cos()) as f32;
                }
                row
            })
            .collect();
        Analysis {
            window,
            filters: filters(BANDS, NFFT, RATE),
            dct,
        }
    }

    fn frames(&self, pcm: &[f32], segment: &Segment) -> Vec<Frame> {
        let start = (segment.start_ms as usize * 16).min(pcm.len());
        let end = (segment.end_ms as usize * 16).min(pcm.len());
        let bins = NFFT / 2 + 1;
        (start..end.saturating_sub(FRAME))
            .step_by(HOP)
            .map(|at| {
                let frame: Vec<f32> = pcm[at..at + FRAME]
                    .iter()
                    .zip(&self.window)
                    .map(|(s, w)| s * w)
                    .collect();
                let p = power(&frame, NFFT);
                let energy = (p.iter().sum::<f32>() + 1e-10).ln();
                let bands: Vec<f32> = (0..BANDS)
                    .map(|b| {
                        let row = &self.filters[b * bins..(b + 1) * bins];
                        (row.iter().zip(&p).map(|(w, v)| w * v).sum::<f32>() + 1e-10).ln()
                    })
                    .collect();
                let mut features = [0f32; DIMS];
                for (c, row) in self.dct.iter().enumerate() {
                    features[c] = row.iter().zip(&bands).map(|(a, b)| a * b).sum();
                }
                Frame {
                    at,
                    energy,
                    features,
                }
            })
            .collect()
    }

    /// The log of the fundamental frequency, 70 to 400 Hz, if the frame is voiced.
    fn pitch(&self, pcm: &[f32], at: usize) -> Option<f32> {
        let x = &pcm[at..at + FRAME];
        let mean = x.iter().sum::<f32>() / FRAME as f32;
        let x: Vec<f32> = x.iter().map(|v| v - mean).collect();
        let (shortest, longest) = ((RATE / 400.0) as usize, (RATE / 70.0) as usize);
        let r: Vec<f32> = (shortest..=longest)
            .map(|lag| {
                let (a, b) = (&x[..FRAME - lag], &x[lag..]);
                let num: f32 = a.iter().zip(b).map(|(p, q)| p * q).sum();
                let den = (a.iter().map(|v| v * v).sum::<f32>()
                    * b.iter().map(|v| v * v).sum::<f32>())
                .sqrt();
                if den > 0.0 { num / den } else { 0.0 }
            })
            .collect();
        let best = r.iter().copied().fold(0.0, f32::max);
        if best < 0.5 {
            return None;
        }
        // The shortest period nearly as strong as the best: the fundamental, not a
        // multiple of it.
        let lag = shortest + r.iter().position(|v| *v >= 0.9 * best)?;
        Some((RATE as f32 / lag as f32).ln())
    }
}

/// Each feature's spread over every speech frame of the recording.
fn spread<'a>(frames: impl Iterator<Item = &'a [f32; DIMS]>) -> [f64; DIMS] {
    let (mut n, mut sum, mut sq) = ([0f64; DIMS], [0f64; DIMS], [0f64; DIMS]);
    for f in frames {
        for d in 0..DIMS {
            if f[d].is_finite() {
                let v = f64::from(f[d]);
                n[d] += 1.0;
                sum[d] += v;
                sq[d] += v * v;
            }
        }
    }
    let mut out = [1f64; DIMS];
    for d in 0..DIMS {
        if n[d] > 1.0 {
            let mean = sum[d] / n[d];
            out[d] = (sq[d] / n[d] - mean * mean).max(1e-6).sqrt();
        }
    }
    out
}

/// One voice: the segments taken to be it, and its features' sums.
#[derive(Clone, Debug)]
struct Group {
    members: Vec<usize>,
    frames: usize,
    sum: [f64; DIMS],
    count: [f64; DIMS],
}

impl Group {
    fn of(segment: usize, frames: &[[f32; DIMS]]) -> Group {
        let mut g = Group {
            members: vec![segment],
            frames: frames.len(),
            sum: [0.0; DIMS],
            count: [0.0; DIMS],
        };
        for f in frames {
            for d in 0..DIMS {
                if f[d].is_finite() {
                    g.sum[d] += f64::from(f[d]);
                    g.count[d] += 1.0;
                }
            }
        }
        g
    }

    fn absorb(&mut self, other: &Group, members: Vec<usize>) {
        self.members.extend(members);
        self.frames += other.frames;
        for d in 0..DIMS {
            self.sum[d] += other.sum[d];
            self.count[d] += other.count[d];
        }
    }

    fn mean(&self, d: usize) -> Option<f64> {
        (self.count[d] > 0.0).then(|| self.sum[d] / self.count[d])
    }

    /// How far apart two voices are, in the recording's spread of each feature.
    fn distance(&self, other: &Group, spread: &[f64; DIMS]) -> f64 {
        let (mut total, mut weight) = (0.0, 0.0);
        for d in 0..DIMS {
            let w = if d == PITCH { PITCH_WEIGHT } else { 1.0 };
            if let (Some(a), Some(b)) = (self.mean(d), other.mean(d)) {
                total += w * ((a - b) / spread[d]).powi(2);
                weight += w;
            }
        }
        if weight == 0.0 {
            f64::INFINITY
        } else {
            (total / weight).sqrt()
        }
    }
}
