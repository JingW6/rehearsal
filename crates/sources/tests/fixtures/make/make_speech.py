#!/usr/bin/env python3
"""Write the speech fixture: an invented meeting voiced by two of macOS's synthetic
voices, as AAC in an M4A, and where each line starts and ends. macOS only (`say`,
`afconvert`); standard library otherwise.

    python3 crates/sources/tests/fixtures/make/make_speech.py

Writes audio/meeting.m4a and audio/meeting.json. Everything said is invented. The
voices change with macOS releases, so the bytes are not the same on every machine; the
committed files are the reference.
"""

import json
import os
import subprocess
import tempfile
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(os.path.dirname(HERE), "audio")
RATE = 16000
GAP = 0.6

LINES = [
    ("Samantha", "Can we move the launch review to Thursday morning?"),
    ("Daniel", "Thursday works for me. I will send the budget numbers by Wednesday."),
    ("Samantha", "Great. Please add the hiring plan to the same document."),
    ("Daniel", "Sure. I will add it tonight."),
    ("Samantha", "Thanks. See you on Thursday."),
]


def main():
    os.makedirs(OUT, exist_ok=True)
    frames = bytearray()
    timings = []
    with tempfile.TemporaryDirectory() as tmp:
        for i, (voice, text) in enumerate(LINES):
            path = os.path.join(tmp, f"{i}.wav")
            subprocess.run(
                ["say", "-v", voice, "--file-format=WAVE", f"--data-format=LEI16@{RATE}", "-o", path, text],
                check=True,
            )
            with wave.open(path) as w:
                assert (w.getframerate(), w.getnchannels(), w.getsampwidth()) == (RATE, 1, 2)
                spoken = w.readframes(w.getnframes())
            start = len(frames) // 2
            frames += spoken
            timings.append(
                {
                    "voice": voice,
                    "text": text,
                    "start_ms": start * 1000 // RATE,
                    "end_ms": (len(frames) // 2) * 1000 // RATE,
                }
            )
            frames += b"\0\0" * int(GAP * RATE)
        joined = os.path.join(tmp, "meeting.wav")
        with wave.open(joined, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(RATE)
            w.writeframes(bytes(frames))
        m4a = os.path.join(OUT, "meeting.m4a")
        subprocess.run(["afconvert", "-f", "m4af", "-d", "aac", "-b", "32000", joined, m4a], check=True)
    with open(os.path.join(OUT, "meeting.json"), "w") as f:
        json.dump(timings, f, indent=2)
        f.write("\n")


if __name__ == "__main__":
    main()
