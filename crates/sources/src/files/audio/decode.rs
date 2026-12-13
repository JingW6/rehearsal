//! A recording's sound, as the speech model hears it: one channel at 16 kHz.
//!
//! Containers and codecs are read by symphonia: WAV, AIFF, CAF, FLAC, MP3, Ogg Vorbis,
//! and MP4 or M4A with AAC or ALAC. Opus is not among them, so an Opus voice note is
//! refused in words rather than guessed at.

use std::io::{Cursor, ErrorKind};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The rate the speech model hears.
pub const RATE: u32 = 16_000;

/// The sound of a recording, mixed to one channel and resampled to [`RATE`].
pub fn pcm16k(bytes: &[u8], media_type: &str) -> Result<Vec<f32>, String> {
    let (mono, rate) = mono(bytes, media_type)?;
    Ok(resample(&mono, rate, RATE))
}

/// The sound of a recording, mixed to one channel, at its own rate.
pub fn mono(bytes: &[u8], media_type: &str) -> Result<(Vec<f32>, u32), String> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let mut hint = Hint::new();
    hint.mime_type(media_type);
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            source,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("its container could not be read ({e})"))?;
    let mut format = probed.format;
    let codecs = symphonia::default::get_codecs();
    let track = format
        .tracks()
        .iter()
        .find(|t| {
            t.codec_params.codec != CODEC_TYPE_NULL
                && t.codec_params.sample_rate.is_some()
                && codecs.get_codec(t.codec_params.codec).is_some()
        })
        .ok_or("it holds no sound this build can decode; Opus is not supported")?;
    let (id, rate) = (track.id, track.codec_params.sample_rate.unwrap_or(RATE));
    let mut decoder = codecs
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("its sound could not be decoded ({e})"))?;
    let mut out = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("it could not be read to the end ({e})")),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged packet is skipped, as players do.
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(format!("its sound could not be decoded ({e})")),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        out.extend(
            buffer
                .samples()
                .chunks(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
    }
    if out.is_empty() {
        return Err("it holds no sound".into());
    }
    Ok((out, rate))
}

/// Resample by windowed sinc. Going down, everything above the new Nyquist frequency is
/// filtered out first, so it does not fold back into speech.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = f64::from(to) / f64::from(from);
    // The pass band, as a fraction of the input's Nyquist frequency.
    let cutoff = ratio.min(1.0) * 0.94;
    // Half the filter's length, in input samples: 24 zero crossings either side.
    let half = (24.0 / cutoff).ceil() as i64;
    let n = (x.len() as f64 * ratio).floor() as usize;
    let last = x.len() as i64 - 1;
    (0..n)
        .map(|i| {
            let t = i as f64 / ratio;
            let centre = t.floor() as i64;
            let mut sum = 0.0;
            for j in (centre - half + 1)..=(centre + half) {
                if j < 0 || j > last {
                    continue;
                }
                let d = t - j as f64;
                let u = d / half as f64;
                if u.abs() >= 1.0 {
                    continue;
                }
                let window = 0.5 * (1.0 + (std::f64::consts::PI * u).cos());
                sum += f64::from(x[j as usize]) * cutoff * sinc(cutoff * d) * window;
            }
            sum as f32
        })
        .collect()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        let p = std::f64::consts::PI * x;
        p.sin() / p
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tone(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        let n = (f64::from(rate) * seconds) as usize;
        (0..n)
            .map(|i| {
                (0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin()) as f32
            })
            .collect()
    }

    /// A 16-bit PCM WAV of the samples, interleaved over `channels`.
    pub(crate) fn wav(samples: &[f32], rate: u32, channels: u16) -> Vec<u8> {
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(channels.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * u32::from(channels) * 2).to_le_bytes());
        b.extend((channels * 2).to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn a_tone_keeps_its_pitch_through_resampling() {
        for from in [44_100, 48_000, 8_000] {
            let out = resample(&tone(1000.0, from, 1.0), from, RATE);
            assert_eq!(out.len(), RATE as usize);
            let want = tone(1000.0, RATE, 1.0);
            // Away from the ends, where the filter runs out of input.
            let err: Vec<f32> = (800..15_200).map(|i| out[i] - want[i]).collect();
            assert!(rms(&err) < 0.005, "{from} Hz: error {}", rms(&err));
        }
    }

    #[test]
    fn sound_above_the_new_nyquist_frequency_does_not_fold_into_speech() {
        // 12 kHz cannot be held at 16 kHz; naive interpolation would leave it at 4 kHz.
        let out = resample(&tone(12_000.0, 48_000, 1.0), 48_000, RATE);
        assert!(rms(&out[800..15_200]) < 0.01, "{}", rms(&out[800..15_200]));
    }

    #[test]
    fn a_stereo_wav_is_mixed_to_one_channel_at_16_khz() {
        // Left a tone, right its inverse but quieter: the mix is half the difference.
        let left = tone(440.0, 22_050, 0.5);
        let stereo: Vec<f32> = left.iter().flat_map(|s| [*s, -s / 2.0]).collect();
        let (mono, rate) = mono(&wav(&stereo, 22_050, 2), "audio/wav").unwrap();
        assert_eq!((rate, mono.len()), (22_050, left.len()));
        assert!(
            (mono[100] - left[100] / 4.0).abs() < 1e-3,
            "{} {}",
            mono[100],
            left[100]
        );
        let pcm = pcm16k(&wav(&stereo, 22_050, 2), "audio/wav").unwrap();
        assert_eq!(pcm.len(), 8_000);
    }

    #[test]
    fn bytes_with_no_sound_are_refused_in_words() {
        let err = pcm16k(b"\0\0\0\x20ftypM4A not really", "audio/mp4").unwrap_err();
        assert!(err.contains("could not"), "{err}");
    }
}
