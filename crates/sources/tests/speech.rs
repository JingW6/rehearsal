//! Package 6.2, sentence 4: a recording transcribed on this machine and split into
//! speaker turns. The meeting in `fixtures/audio` is invented and voiced by two of
//! macOS's synthetic voices (`fixtures/make/make_speech.py`).

use std::path::Path;

use serde::Deserialize;
use sources::files::audio::{Local, Speech, decode, voices, whisper::Segment};

#[derive(Deserialize)]
struct Line {
    voice: String,
    text: String,
    start_ms: u64,
    end_ms: u64,
}

fn fixture() -> (Vec<u8>, Vec<Line>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio");
    let bytes = std::fs::read(dir.join("meeting.m4a")).unwrap();
    let lines = serde_json::from_slice(&std::fs::read(dir.join("meeting.json")).unwrap()).unwrap();
    (bytes, lines)
}

fn segments(lines: &[&Line]) -> Vec<Segment> {
    lines
        .iter()
        .map(|l| Segment {
            start_ms: l.start_ms,
            end_ms: l.end_ms,
            text: l.text.clone(),
        })
        .collect()
}

#[test]
fn two_voices_in_a_meeting_are_told_apart_and_one_voice_is_one_speaker() {
    let (bytes, lines) = fixture();
    let pcm = decode::pcm16k(&bytes, "audio/mp4").unwrap();
    // AAC in an M4A, decoded at 16 kHz, lasting as long as the lines and their gaps.
    let last = lines.last().unwrap().end_ms;
    let ms = pcm.len() as u64 * 1000 / 16_000;
    assert!(
        (last..last + 1_200).contains(&ms),
        "{ms} ms for {last} ms of lines"
    );

    let all: Vec<&Line> = lines.iter().collect();
    let who = voices::speakers(&pcm, &segments(&all));
    let want: Vec<u32> = {
        let first = &lines[0].voice;
        lines
            .iter()
            .map(|l| if &l.voice == first { 1 } else { 2 })
            .collect()
    };
    assert_eq!(who, want);

    let one: Vec<&Line> = lines.iter().filter(|l| l.voice == lines[0].voice).collect();
    assert_eq!(voices::speakers(&pcm, &segments(&one)), vec![1; one.len()]);
}

/// The real model on the meeting. It needs the speech models, which no test fetches: run
/// `rehearsal audio install`, then
/// `REHEARSAL_SPEECH_MODELS=<data>/models/speech cargo test -p sources --test speech -- --ignored`.
#[test]
#[ignore = "needs the speech models installed"]
fn the_meeting_is_transcribed_on_this_machine_into_turns_by_voice() {
    let Some(dir) = std::env::var_os("REHEARSAL_SPEECH_MODELS") else {
        panic!("set REHEARSAL_SPEECH_MODELS to the installed models folder");
    };
    let (bytes, lines) = fixture();
    let started = std::time::Instant::now();
    let transcript = Local::new(dir).transcribe(&bytes, "audio/mp4").unwrap();
    eprintln!("transcribed in {:.1?}: {transcript:#?}", started.elapsed());

    // One turn per line, the voices alternating as they were spoken.
    let speakers: Vec<u32> = transcript.turns.iter().map(|t| t.speaker).collect();
    assert_eq!(speakers, [1, 2, 1, 2, 1]);
    for (turn, line) in transcript.turns.iter().zip(&lines) {
        let words = |s: &str| {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let (heard, said) = (words(&turn.text), words(&line.text));
        let missed: Vec<&String> = said.iter().filter(|w| !heard.contains(w)).collect();
        assert!(missed.len() <= 1, "{:?} for {:?}", turn.text, line.text);
        // Each turn starts within half a second of its line.
        assert!(
            turn.start_ms.abs_diff(line.start_ms) <= 500,
            "{turn:?} for {}",
            line.start_ms
        );
        assert!(
            turn.end_ms.abs_diff(line.end_ms) <= 800,
            "{turn:?} for {}",
            line.end_ms
        );
    }
}
