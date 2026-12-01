"""Write the two Kabar laptop chimes into assets/ (standard library only, deterministic).

done.wav: two rising notes, for "Claude selesai".
attention.wav: four alternating notes, for "Claude butuh Anda" (permission, question, stopped).
"""
import math
import struct
import wave
from pathlib import Path

RATE = 22050
PEAK = 0.55 * 32767
OUT = Path(__file__).resolve().parent.parent / "assets"


def note(freq, seconds):
    n = int(RATE * seconds)
    attack = int(RATE * 0.008)
    samples = []
    for i in range(n):
        t = i / RATE
        env = min(1.0, i / attack) * math.exp(-5.0 * t / seconds)
        wave_ = math.sin(2 * math.pi * freq * t) + 0.25 * math.sin(4 * math.pi * freq * t)
        samples.append(env * wave_ / 1.25)
    return samples


def chime(notes, gap=0.02):
    out = []
    for freq, seconds in notes:
        out += note(freq, seconds) + [0.0] * int(RATE * gap)
    return out


def write(name, samples):
    with wave.open(str(OUT / name), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(s * PEAK)) for s in samples))


OUT.mkdir(exist_ok=True)
write("done.wav", chime([(784, 0.13), (1047, 0.24)]))
write("attention.wav", chime([(1047, 0.11), (784, 0.11), (1047, 0.11), (784, 0.2)]))
