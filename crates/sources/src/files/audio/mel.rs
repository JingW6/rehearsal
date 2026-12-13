//! Mel filter banks and a power spectrum, for the speech model's input and for telling
//! voices apart.
//!
//! The filters are the ones Whisper was trained with: librosa's defaults, the Slaney mel
//! scale (linear below 1 kHz, logarithmic above) and Slaney's area normalisation, laid
//! out as `n_mels` rows of `n_fft / 2 + 1` weights.

/// Hz to mel on the Slaney scale.
fn mel(hz: f64) -> f64 {
    const STEP: f64 = 200.0 / 3.0;
    let log_step = 6.4f64.ln() / 27.0;
    if hz >= 1000.0 {
        1000.0 / STEP + (hz / 1000.0).ln() / log_step
    } else {
        hz / STEP
    }
}

/// Mel to Hz on the Slaney scale.
fn hz(mel: f64) -> f64 {
    const STEP: f64 = 200.0 / 3.0;
    let log_step = 6.4f64.ln() / 27.0;
    let knee = 1000.0 / STEP;
    if mel >= knee {
        1000.0 * (log_step * (mel - knee)).exp()
    } else {
        mel * STEP
    }
}

/// `n_mels` triangular filters over `0..rate/2`, each normalised to unit area.
pub fn filters(n_mels: usize, n_fft: usize, rate: f64) -> Vec<f32> {
    let bins = n_fft / 2 + 1;
    let top = mel(rate / 2.0);
    let edges: Vec<f64> = (0..n_mels + 2)
        .map(|i| hz(top * i as f64 / (n_mels + 1) as f64))
        .collect();
    let mut out = vec![0f32; n_mels * bins];
    for m in 0..n_mels {
        let (lo, mid, hi) = (edges[m], edges[m + 1], edges[m + 2]);
        let norm = 2.0 / (hi - lo);
        for k in 0..bins {
            let f = rate * k as f64 / n_fft as f64;
            let rise = (f - lo) / (mid - lo);
            let fall = (hi - f) / (hi - mid);
            out[m * bins + k] = (rise.min(fall).max(0.0) * norm) as f32;
        }
    }
    out
}

/// The power spectrum of `frame` (at most `n` samples, zero-padded), `n` a power of two:
/// `n / 2 + 1` bins.
pub fn power(frame: &[f32], n: usize) -> Vec<f32> {
    let (mut re, mut im) = (vec![0f32; n], vec![0f32; n]);
    re[..frame.len().min(n)].copy_from_slice(&frame[..frame.len().min(n)]);
    fft(&mut re, &mut im);
    (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// In-place radix-2 FFT; the length is a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (angle * k as f64).sin_cos();
                let (wr, wi) = (c as f32, s as f32);
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slaney_scale_is_linear_below_1_khz_and_logarithmic_above() {
        assert!((mel(1000.0) - 15.0).abs() < 1e-9);
        assert!((mel(500.0) - 7.5).abs() < 1e-9);
        // 6.4 times 1 kHz is 27 mels above it.
        assert!((mel(6400.0) - 42.0).abs() < 1e-9);
        for f in [0.0, 300.0, 999.0, 1000.0, 2500.0, 8000.0] {
            assert!((hz(mel(f)) - f).abs() < 1e-6, "{f}");
        }
    }

    /// Whisper's 80 filters over 201 bins, as `librosa.filters.mel(sr=16000, n_fft=400,
    /// n_mels=80)` gives them.
    #[test]
    fn whispers_filters_peak_where_librosa_puts_them_with_unit_area() {
        let f = filters(80, 400, 16_000.0);
        assert_eq!(f.len(), 80 * 201);
        let row = |m: usize| &f[m * 201..(m + 1) * 201];
        // Filter 0 runs from 0 Hz to 74.5 Hz and peaks at 37.2 Hz; bin 1 (40 Hz) is just
        // past the peak. Whisper's own filters hold 0.02486259 there.
        assert!((row(0)[1] - 0.024_862_594).abs() < 1e-8, "{}", row(0)[1]);
        assert_eq!(row(0)[0], 0.0);
        assert_eq!(row(0)[2], 0.0);
        // Each filter has unit area in Hz, as near as 40 Hz bins can show it.
        for m in 0..80 {
            let area: f32 = row(m).iter().sum::<f32>() * 40.0;
            assert!((area - 1.0).abs() < 0.08, "filter {m}: {area}");
        }
        // The last filter peaks near the top of the band, not at its middle.
        let peak = row(79)
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| k)
            .unwrap();
        assert!((185..=195).contains(&peak), "{peak}");
    }

    #[test]
    fn the_fft_finds_a_tone_in_its_bin() {
        let n = 512;
        let frame: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 32.0 * i as f32 / n as f32).cos())
            .collect();
        let p = power(&frame, n);
        let peak = p
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(peak, 32);
        assert!((p[32] - (n as f32 / 2.0).powi(2)).abs() < 1.0, "{}", p[32]);
        assert!(p[31] < 1e-3 && p[33] < 1e-3);
    }
}
