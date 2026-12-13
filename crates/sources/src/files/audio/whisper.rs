//! Whisper base.en on candle, on the CPU: a recording's 16 kHz sound to timed segments of
//! text.
//!
//! Decoding is greedy, with Whisper's own timestamp rules, and moves through the
//! recording thirty seconds at a time, from the last complete segment, as the reference
//! implementation does. A window the model judges silent is skipped rather than given
//! words. Nothing leaves the machine.

use std::collections::HashMap;
use std::path::Path;

use candle_core::{Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::whisper::{
    self as w, HOP_LENGTH, N_FRAMES, N_SAMPLES, audio as whisper_audio, model::Whisper,
};
use serde::Deserialize;

/// One timed stretch of text, from the start of the recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Timestamp tokens per second.
const STEPS_PER_SECOND: f64 = 50.0;
/// Mel frames per timestamp token.
const FRAMES_PER_STEP: usize = 2;
/// The first timestamp may be at most one second in.
const MAX_INITIAL: u32 = 50;
const NO_SPEECH: f64 = 0.6;
const LOW_LOGPROB: f64 = -1.0;

// ---------------------------------------------------------------------------
// Tokens

/// The tokens the decoder needs to know by name, and the text of every token.
pub struct Vocab {
    /// Each token's bytes, by id; special tokens have none.
    bytes: Vec<Vec<u8>>,
    pub rules: Rules,
}

#[derive(Deserialize)]
struct TokenizerFile {
    model: BpeModel,
    added_tokens: Vec<Added>,
}

#[derive(Deserialize)]
struct BpeModel {
    vocab: HashMap<String, u32>,
}

#[derive(Deserialize)]
struct Added {
    id: u32,
    content: String,
}

/// GPT-2's byte-level alphabet: each byte as a printable character, inverted.
fn unicode_bytes() -> HashMap<char, u8> {
    let mut printable: Vec<u32> = (u32::from(b'!')..=u32::from(b'~'))
        .chain(0xA1..=0xAC)
        .chain(0xAE..=0xFF)
        .collect();
    let mut chars = printable.clone();
    let mut n = 0;
    for b in 0..256u32 {
        if !printable.contains(&b) {
            printable.push(b);
            chars.push(256 + n);
            n += 1;
        }
    }
    printable
        .into_iter()
        .zip(chars)
        .filter_map(|(b, c)| Some((char::from_u32(c)?, u8::try_from(b).ok()?)))
        .collect()
}

impl Vocab {
    /// From a Hugging Face `tokenizer.json`, with the model's suppressed tokens.
    pub fn from_json(text: &str, vocab_size: usize, config: &Config) -> Result<Vocab, String> {
        let file: TokenizerFile =
            serde_json::from_str(text).map_err(|e| format!("tokenizer.json: {e}"))?;
        let alphabet = unicode_bytes();
        let mut bytes = vec![Vec::new(); vocab_size];
        for (token, id) in &file.model.vocab {
            if let Some(slot) = bytes.get_mut(*id as usize) {
                *slot = token
                    .chars()
                    .filter_map(|c| alphabet.get(&c).copied())
                    .collect();
            }
        }
        let special: HashMap<&str, u32> = file
            .added_tokens
            .iter()
            .map(|a| (a.content.as_str(), a.id))
            .collect();
        let id = |name: &str| {
            special
                .get(name)
                .copied()
                .ok_or_else(|| format!("tokenizer.json has no {name}"))
        };
        let no_timestamps = id(w::NO_TIMESTAMPS_TOKEN)?;
        let rules = Rules {
            eot: id(w::EOT_TOKEN)?,
            sot: id(w::SOT_TOKEN)?,
            no_timestamps,
            timestamp_begin: no_timestamps + 1,
            no_speech: w::NO_SPEECH_TOKENS
                .iter()
                .find_map(|t| special.get(t).copied()),
            suppress: config.suppress_tokens.clone(),
            begin_suppress: config.begin_suppress_tokens.clone(),
        };
        Ok(Vocab { bytes, rules })
    }

    /// The text of a run of tokens; timestamps and special tokens say nothing.
    pub fn text(&self, tokens: &[u32]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter(|t| **t < self.rules.eot)
            .filter_map(|t| self.bytes.get(*t as usize))
            .flatten()
            .copied()
            .collect();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }
}

/// What the decoder may say next: Whisper's suppressed tokens and its timestamp rules.
#[derive(Clone, Debug)]
pub struct Rules {
    pub eot: u32,
    pub sot: u32,
    pub no_timestamps: u32,
    pub timestamp_begin: u32,
    pub no_speech: Option<u32>,
    pub suppress: Vec<u32>,
    pub begin_suppress: Vec<u32>,
}

impl Rules {
    fn is_timestamp(&self, t: u32) -> bool {
        t >= self.timestamp_begin
    }

    /// Rule out, in `logits`, every token that may not follow `sampled`.
    pub fn mask(&self, sampled: &[u32], logits: &mut [f32]) {
        let tb = self.timestamp_begin as usize;
        let eot = self.eot as usize;
        let off = |l: &mut [f32], from: usize, to: usize| {
            let n = l.len();
            l[from.min(n)..to.min(n)].fill(f32::NEG_INFINITY)
        };
        for t in &self.suppress {
            off(logits, *t as usize, *t as usize + 1);
        }
        // Start of transcript, languages, tasks, no-speech and no-timestamps.
        off(logits, eot + 1, tb);
        if sampled.is_empty() {
            for t in &self.begin_suppress {
                off(logits, *t as usize, *t as usize + 1);
            }
        }
        // Timestamps come in pairs, except right before the end.
        let last = sampled.last().is_some_and(|t| self.is_timestamp(*t));
        let penultimate = sampled.len() < 2 || self.is_timestamp(sampled[sampled.len() - 2]);
        if last {
            if penultimate {
                off(logits, tb, usize::MAX);
            } else {
                off(logits, 0, eot);
            }
        }
        // They never go back, and a segment has some length.
        if let Some(prev) = sampled.iter().rev().find(|t| self.is_timestamp(**t)) {
            let floor = if last && !penultimate {
                *prev
            } else {
                prev + 1
            };
            off(logits, tb, floor as usize);
        }
        if sampled.is_empty() {
            // It starts with a timestamp, within the first second.
            off(logits, 0, tb);
            off(logits, tb + MAX_INITIAL as usize + 1, usize::MAX);
        }
        // When a timestamp is likelier than any one word, say the timestamp.
        let logprobs = log_softmax(logits);
        let stamps = log_sum_exp(&logprobs[tb.min(logprobs.len())..]);
        let best_text = logprobs[..tb.min(logprobs.len())]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        if stamps > best_text {
            off(logits, 0, tb);
        }
    }
}

fn log_softmax(x: &[f32]) -> Vec<f32> {
    let lse = log_sum_exp(x);
    x.iter().map(|v| v - lse).collect()
}

fn log_sum_exp(x: &[f32]) -> f32 {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if max == f32::NEG_INFINITY {
        return max;
    }
    max + x.iter().map(|v| (v - max).exp()).sum::<f32>().ln()
}

/// A piece of one window's output, in seconds from the window's start.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: f64,
    pub end: f64,
    pub tokens: Vec<u32>,
}

/// Cut one window's sampled tokens into timed pieces, and say how many mel frames to
/// move on: to the end of the window when its last segment closed, else to the start of
/// the unfinished one, which the next window reads again.
pub fn pieces(tokens: &[u32], rules: &Rules, window: usize) -> (Vec<Piece>, usize) {
    let stamp = |t: u32| rules.is_timestamp(t);
    let at = |t: u32| f64::from(t - rules.timestamp_begin) / STEPS_PER_SECOND;
    let n = tokens.len();
    let single_ending = n >= 2 && !stamp(tokens[n - 2]) && stamp(tokens[n - 1]);
    let pairs: Vec<usize> = (1..n)
        .filter(|&i| stamp(tokens[i - 1]) && stamp(tokens[i]))
        .collect();
    let words = |s: &[u32]| s.iter().copied().filter(|t| !stamp(*t)).collect::<Vec<_>>();
    let mut out = Vec::new();
    let advance = if pairs.is_empty() {
        let end = tokens
            .iter()
            .rev()
            .find(|t| stamp(**t) && **t != rules.timestamp_begin)
            .map_or(
                window as f64 * HOP_LENGTH as f64 / w::SAMPLE_RATE as f64,
                |t| at(*t),
            );
        let start = tokens
            .first()
            .filter(|t| stamp(**t))
            .map_or(0.0, |t| at(*t));
        out.push(Piece {
            start,
            end,
            tokens: words(tokens),
        });
        window
    } else {
        let mut cuts = pairs;
        if single_ending {
            cuts.push(n);
        }
        let mut last = 0;
        for cut in cuts {
            let s = &tokens[last..cut];
            if stamp(s[0]) && stamp(s[s.len() - 1]) {
                out.push(Piece {
                    start: at(s[0]),
                    end: at(s[s.len() - 1]),
                    tokens: words(s),
                });
            }
            last = cut;
        }
        if single_ending {
            window
        } else {
            let resume = (tokens[last - 1] - rules.timestamp_begin) as usize * FRAMES_PER_STEP;
            if resume == 0 {
                window
            } else {
                resume.min(window)
            }
        }
    };
    out.retain(|p| !p.tokens.is_empty());
    (out, advance)
}

// ---------------------------------------------------------------------------
// The model

/// The model's shape, and the tokens it never says.
#[derive(Clone, Debug, Deserialize)]
pub struct Config {
    #[serde(flatten)]
    pub model: w::Config,
    #[serde(default)]
    pub suppress_tokens: Vec<u32>,
    #[serde(default)]
    pub begin_suppress_tokens: Vec<u32>,
}

/// Whisper, loaded from a folder holding `config.json`, `tokenizer.json` and
/// `model.safetensors`.
pub struct Engine {
    model: Whisper,
    config: w::Config,
    vocab: Vocab,
    filters: Vec<f32>,
    device: Device,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("the speech model failed: {e}")
}

impl Engine {
    pub fn load(dir: &Path) -> Result<Engine, String> {
        let read = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| format!("{name} could not be read: {e}"))
        };
        let config: Config = serde_json::from_slice(&read("config.json")?)
            .map_err(|e| format!("config.json: {e}"))?;
        let mut model_config = config.model.clone();
        model_config.suppress_tokens = config.suppress_tokens.clone();
        let tokenizer = String::from_utf8(read("tokenizer.json")?)
            .map_err(|_| "tokenizer.json is not text".to_owned())?;
        let vocab = Vocab::from_json(&tokenizer, model_config.vocab_size, &config)?;
        let device = Device::Cpu;
        let vb =
            VarBuilder::from_buffered_safetensors(read("model.safetensors")?, w::DTYPE, &device)
                .map_err(err)?;
        let model = Whisper::load(&vb, model_config.clone()).map_err(err)?;
        let filters =
            super::mel::filters(model_config.num_mel_bins, w::N_FFT, w::SAMPLE_RATE as f64);
        Ok(Engine {
            model,
            config: model_config,
            vocab,
            filters,
            device,
        })
    }

    /// Timed segments of text for 16 kHz mono sound.
    pub fn segments(&mut self, pcm: &[f32]) -> Result<Vec<Segment>, String> {
        let content = pcm.len() / HOP_LENGTH;
        let mut padded = pcm.to_vec();
        padded.resize(pcm.len() + N_SAMPLES, 0.0);
        let mel = whisper_audio::pcm_to_mel(&self.config, &padded, &self.filters);
        let n_mels = self.config.num_mel_bins;
        let frames = mel.len() / n_mels;
        let mel = Tensor::from_vec(mel, (1, n_mels, frames), &self.device).map_err(err)?;
        let ms = |s: f64| (s * 1000.0).round().max(0.0) as u64;
        let total_ms = pcm.len() as u64 * 1000 / w::SAMPLE_RATE as u64;
        let mut out = Vec::new();
        let mut seek = 0;
        while seek < content {
            let window = (content - seek).min(N_FRAMES);
            let offset = (seek * HOP_LENGTH) as f64 / w::SAMPLE_RATE as f64;
            let input = mel.narrow(2, seek, N_FRAMES).map_err(err)?;
            let features = self.model.encoder.forward(&input, true).map_err(err)?;
            let decoded = self.decode(&features)?;
            if decoded.no_speech > NO_SPEECH && decoded.avg_logprob < LOW_LOGPROB {
                seek += window;
                continue;
            }
            let (found, advance) = pieces(&decoded.tokens, &self.vocab.rules, window);
            for p in found {
                let text = self.vocab.text(&p.tokens);
                if text.is_empty() {
                    continue;
                }
                let start = ms(offset + p.start).min(total_ms);
                out.push(Segment {
                    start_ms: start,
                    end_ms: ms(offset + p.end).clamp(start, total_ms),
                    text,
                });
            }
            seek += advance.max(1);
        }
        Ok(out)
    }

    /// One window, greedily, under the rules.
    fn decode(&mut self, features: &Tensor) -> Result<Decoded, String> {
        let rules = &self.vocab.rules;
        let mut tokens = vec![rules.sot];
        let begin = tokens.len();
        let (mut sum_logprob, mut no_speech) = (0f64, 0f64);
        for i in 0..self.config.max_target_positions / 2 {
            let input = Tensor::new(tokens.as_slice(), &self.device)
                .and_then(|t| t.unsqueeze(0))
                .map_err(err)?;
            let ys = self
                .model
                .decoder
                .forward(&input, features, i == 0)
                .map_err(err)?;
            let (_, len, _) = ys.dims3().map_err(err)?;
            let logits = self
                .model
                .decoder
                .final_linear(&ys.i((..1, len - 1..)).map_err(err)?)
                .and_then(|l| l.i(0))
                .and_then(|l| l.i(0))
                .map_err(err)?;
            let mut logits: Vec<f32> = logits.to_vec1().map_err(err)?;
            if i == 0
                && let Some(t) = rules.no_speech
            {
                let lp = log_softmax(&logits);
                no_speech = f64::from(lp[t as usize].exp());
            }
            rules.mask(&tokens[begin..], &mut logits);
            let (next, _) = logits
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .ok_or_else(|| err("no logits"))?;
            let next = next as u32;
            sum_logprob += f64::from(log_softmax(&logits)[next as usize]);
            if next == rules.eot {
                break;
            }
            tokens.push(next);
        }
        let sampled = tokens[begin..].to_vec();
        Ok(Decoded {
            avg_logprob: sum_logprob / (sampled.len() + 1) as f64,
            tokens: sampled,
            no_speech,
        })
    }
}

struct Decoded {
    tokens: Vec<u32>,
    no_speech: f64,
    avg_logprob: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const TB: u32 = 50_363;

    fn rules() -> Rules {
        Rules {
            eot: 50_256,
            sot: 50_257,
            no_timestamps: 50_362,
            timestamp_begin: TB,
            no_speech: Some(50_361),
            suppress: vec![1, 2],
            begin_suppress: vec![220, 50_256],
        }
    }

    /// The tokens a fresh mask leaves open after `sampled`, when every word is equally
    /// likely and timestamps are not.
    fn open(sampled: &[u32]) -> Vec<u32> {
        let mut logits = vec![0f32; 51_864];
        logits[TB as usize..].fill(-20.0);
        rules().mask(sampled, &mut logits);
        (0..51_864u32)
            .filter(|t| logits[*t as usize].is_finite())
            .collect()
    }

    fn ts(seconds: f64) -> u32 {
        TB + (seconds * STEPS_PER_SECOND).round() as u32
    }

    #[test]
    fn it_starts_with_a_timestamp_within_the_first_second() {
        let first = open(&[]);
        assert_eq!(first.first(), Some(&TB));
        assert_eq!(first.last(), Some(&ts(1.0)));
        assert_eq!(first.len(), 51);
    }

    #[test]
    fn timestamps_come_in_pairs_and_never_go_back() {
        // After an opening timestamp and words, the closing one comes no earlier than the
        // opening, and the end may come too.
        let after_words = open(&[ts(0.4), 300, 301]);
        assert!(after_words.contains(&301) && after_words.contains(&50_256));
        assert!(!after_words.contains(&ts(0.38)), "a timestamp went back");
        assert!(after_words.contains(&ts(0.42)));
        // Words then a closing timestamp: the next is the opening of the next segment,
        // at or after it, or the end; never a word.
        let closed = open(&[ts(0.0), 300, ts(2.0)]);
        assert!(
            closed.iter().all(|t| *t == 50_256 || *t >= ts(2.0)),
            "{:?}",
            &closed[..3]
        );
        // A pair just closed and opened: words now, not a third timestamp.
        let opened = open(&[ts(0.0), 300, ts(2.0), ts(2.0)]);
        assert!(opened.iter().all(|t| *t < TB), "{:?}", opened.last());
        // Special tokens are never said, nor suppressed ones.
        assert!(!opened.contains(&50_257) && !opened.contains(&50_362) && !opened.contains(&1));
    }

    #[test]
    fn a_timestamp_likelier_than_any_word_is_said() {
        let mut logits = vec![0f32; 51_864];
        // One word is likelier than any single timestamp, but not than all of them.
        logits[300] = 5.0;
        rules().mask(&[ts(0.0), 300], &mut logits);
        assert!(logits[300].is_infinite(), "the word was kept");
        assert!(logits[ts(3.0) as usize].is_finite());
    }

    #[test]
    fn a_windows_tokens_become_timed_pieces_and_it_moves_on_from_the_last_whole_one() {
        let r = rules();
        // Two whole segments, then one cut off by the window's end.
        let tokens = [ts(0.0), 10, 11, ts(2.4), ts(2.4), 12, ts(5.0), ts(5.0), 13];
        let (found, advance) = pieces(&tokens, &r, 3000);
        assert_eq!(
            found,
            [
                Piece {
                    start: 0.0,
                    end: 2.4,
                    tokens: vec![10, 11]
                },
                Piece {
                    start: 2.4,
                    end: 5.0,
                    tokens: vec![12]
                },
            ]
        );
        // The unfinished segment starts at 5 s: 500 mel frames in.
        assert_eq!(advance, 500);
        // Ending on a single timestamp: every segment is whole, the window is done.
        let tokens = [ts(0.0), 10, ts(2.4), ts(2.4), 12, ts(7.0)];
        let (found, advance) = pieces(&tokens, &r, 3000);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[1],
            Piece {
                start: 2.4,
                end: 7.0,
                tokens: vec![12]
            }
        );
        assert_eq!(advance, 3000);
        // One segment with no pair: it runs to its last timestamp.
        let (found, advance) = pieces(&[ts(0.5), 10, 11, ts(3.0)], &r, 1200);
        assert_eq!(
            found,
            [Piece {
                start: 0.5,
                end: 3.0,
                tokens: vec![10, 11]
            }]
        );
        assert_eq!(advance, 1200);
        // Nothing said: no piece, and on to the next window.
        assert_eq!(pieces(&[], &r, 3000), (vec![], 3000));
    }

    #[test]
    fn byte_level_tokens_decode_to_text() {
        let json = r#"{"model":{"vocab":{"Hello":0,"Ġworld":1,"Ã©":2,"!":3}},
            "added_tokens":[{"id":4,"content":"<|endoftext|>"},{"id":5,"content":"<|startoftranscript|>"},
            {"id":6,"content":"<|notimestamps|>"}]}"#;
        let config = Config {
            model: w::Config {
                num_mel_bins: 80,
                max_source_positions: 1500,
                d_model: 8,
                encoder_attention_heads: 1,
                encoder_layers: 1,
                vocab_size: 8,
                max_target_positions: 8,
                decoder_attention_heads: 1,
                decoder_layers: 1,
                suppress_tokens: vec![],
            },
            suppress_tokens: vec![],
            begin_suppress_tokens: vec![],
        };
        let vocab = Vocab::from_json(json, 8, &config).unwrap();
        assert_eq!(vocab.text(&[0, 1, 3]), "Hello world!");
        // "é" is two bytes, each its own character in the byte-level alphabet.
        assert_eq!(vocab.text(&[2, 7, 4]), "é");
        assert_eq!(
            (vocab.rules.no_timestamps, vocab.rules.timestamp_begin),
            (6, 7)
        );
    }
}
