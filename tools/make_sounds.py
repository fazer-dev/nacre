#!/usr/bin/env python3
"""Generate Glass's interface sounds (original, synthesised here): crates/glass-ui/assets/sounds/*.wav
Bubbly pitch sweeps, glassy bells and soft air, 48 kHz mono 16 bit. Run from anywhere; the output is deterministic."""
import math
import os
import random
import struct
import wave

RATE = 48000
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "glass-ui", "assets", "sounds")


def silence(seconds):
    return [0.0] * int(RATE * seconds)


def bubble(f0, f1, dur, level=0.8, sweep=0.35, attack=0.004, shape=0.22, h2=0.12, h3=0.04):
    """A drop of sound: the pitch glides from f0 to f1, the loudness rises quickly and fades smoothly."""
    n = int(RATE * dur)
    out, phase = [], 0.0
    for i in range(n):
        t = i / RATE
        f = f1 + (f0 - f1) * math.exp(-t / (dur * sweep))
        phase += 2 * math.pi * f / RATE
        env = (1 - math.exp(-t / (attack / 3))) * math.exp(-t / (dur * shape))
        tail = min(1.0, (n - i) / (RATE * 0.006))
        out.append(level * env * tail * (math.sin(phase) + h2 * math.sin(2 * phase) + h3 * math.sin(3 * phase)))
    return out


def bell(freq, dur, level=0.6, shape=0.3, attack=0.003):
    """A small glass chime: a few slightly stretched partials, the high ones fading first."""
    n = int(RATE * dur)
    parts = [(1.0, 1.0, 1.0), (2.005, 0.35, 0.6), (3.01, 0.16, 0.4), (4.2, 0.07, 0.25)]
    out = []
    for i in range(n):
        t = i / RATE
        s = sum(a * math.sin(2 * math.pi * freq * m * t) * math.exp(-t / (dur * shape * d)) for m, a, d in parts)
        tail = min(1.0, (n - i) / (RATE * 0.01))
        out.append(level * (1 - math.exp(-t / (attack / 3))) * tail * s)
    return out


def air(dur, level, low_from, low_to, attack=0.3, seed=1):
    """Soft moving noise: a whoosh. The brightness glides between two filter settings."""
    rnd = random.Random(seed)
    n = int(RATE * dur)
    out, a, b = [], 0.0, 0.0
    for i in range(n):
        x = i / n
        cut = low_from * (low_to / low_from) ** x
        k = 1 - math.exp(-2 * math.pi * cut / RATE)
        a += k * (rnd.uniform(-1, 1) - a)
        b += k * (a - b)
        env = math.sin(math.pi * min(1.0, x / attack) / 2) if x < attack else math.cos(math.pi * (x - attack) / (1 - attack) / 2) ** 2
        out.append(level * 3.2 * env * b)
    return out


def mix(*parts):
    """parts: (start seconds, samples)"""
    n = max(int(RATE * at) + len(s) for at, s in parts)
    out = [0.0] * n
    for at, s in parts:
        o = int(RATE * at)
        for i, v in enumerate(s):
            out[o + i] += v
    return out


def room(s, gap=0.043, level=0.18, times=3):
    """A few quiet reflections, for a little space around a sound."""
    return mix((0, s), *[((k + 1) * gap, [v * level ** (k + 1) for v in s]) for k in range(times)])


def write(name, s, peak):
    top = max(abs(v) for v in s) or 1.0
    k = peak / top
    fade = int(RATE * 0.002)
    for i in range(min(fade, len(s))):
        s[i] *= i / fade
        s[-1 - i] *= i / fade
    with wave.open(os.path.join(OUT, name + ".wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", int(max(-1, min(1, v * k)) * 32767)) for v in s))


C5, D5, E5, G5, A5, C6, D6, E6, G6 = 523.25, 587.33, 659.25, 783.99, 880.0, 1046.5, 1174.66, 1318.51, 1567.98

SOUNDS = {
    # name: (samples, peak loudness)
    "tap": (bubble(620, 1040, 0.055, shape=0.2), 0.34),
    "hover": (bubble(1300, 1500, 0.030, shape=0.18, h2=0.02), 0.12),
    "key": (mix((0, bubble(420, 300, 0.032, shape=0.14)), (0, air(0.018, 0.25, 5000, 2500, 0.1, 7))), 0.16),
    "toggle-on": (mix((0, bubble(520, 820, 0.07)), (0.055, bubble(780, 1320, 0.1))), 0.4),
    "toggle-off": (mix((0, bubble(900, 640, 0.07)), (0.055, bubble(620, 360, 0.11))), 0.38),
    "slide": (bubble(980, 1180, 0.030, shape=0.2, h2=0.05), 0.2),
    "pop": (bubble(300, 1150, 0.085, sweep=0.22, shape=0.25), 0.45),
    "page": (mix((0, air(0.11, 0.35, 900, 4200, 0.35, 2)), (0.015, bubble(700, 940, 0.07, level=0.35))), 0.24),
    "window-open": (room(mix((0, bubble(260, 620, 0.17, sweep=0.3, shape=0.35)), (0.05, bell(G5, 0.2, 0.22)), (0, air(0.16, 0.18, 500, 3500, 0.5, 3)))), 0.42),
    "window-close": (mix((0, bubble(640, 230, 0.15, sweep=0.3, shape=0.3)), (0, air(0.13, 0.2, 3200, 400, 0.2, 4))), 0.4),
    "minimize": (mix((0, bubble(760, 300, 0.13, shape=0.28)), (0.07, bubble(420, 190, 0.1, level=0.5))), 0.36),
    "restore": (mix((0, bubble(300, 620, 0.11)), (0.06, bubble(560, 940, 0.1, level=0.6))), 0.36),
    "maximize": (room(mix((0, bubble(340, 760, 0.12)), (0.045, bubble(520, 1180, 0.13, level=0.7)))), 0.38),
    "unmaximize": (mix((0, bubble(900, 520, 0.11)), (0.045, bubble(620, 380, 0.12, level=0.7))), 0.35),
    "snap": (mix((0, bubble(480, 880, 0.05, shape=0.18)), (0.035, bell(C6, 0.12, 0.35, 0.22))), 0.38),
    "menu-open": (mix((0, bubble(520, 780, 0.08, shape=0.3)), (0, air(0.07, 0.12, 1200, 4000, 0.4, 5))), 0.28),
    "menu-close": (bubble(700, 470, 0.065, shape=0.25), 0.22),
    "launcher-open": (room(mix((0, bubble(300, 520, 0.11)), (0.045, bubble(470, 790, 0.12, level=0.75)), (0.09, bubble(690, 1060, 0.14, level=0.6)))), 0.4),
    "launcher-close": (mix((0, bubble(820, 540, 0.08)), (0.04, bubble(540, 320, 0.11, level=0.7))), 0.3),
    "notify": (room(mix((0, bell(E6, 0.34, 0.6)), (0.12, bell(A5 * 2, 0.45, 0.55))), 0.09, 0.2, 2), 0.46),
    "success": (room(mix((0, bell(C6, 0.22)), (0.08, bell(E6, 0.22)), (0.16, bell(G6, 0.42))), 0.07, 0.18, 2), 0.44),
    "error": (mix((0, bubble(330, 300, 0.15, shape=0.35, h2=0.3, h3=0.12)), (0.14, bubble(250, 205, 0.22, shape=0.35, h2=0.3, h3=0.12))), 0.46),
    "desktop": (mix((0, air(0.2, 0.55, 500, 3000, 0.55, 6)), (0.05, bubble(420, 660, 0.13, level=0.3))), 0.3),
    "lock": (mix((0, bubble(700, 460, 0.09)), (0.09, bubble(360, 240, 0.16)), (0.09, bell(C5, 0.2, 0.18))), 0.4),
    "unlock": (room(mix((0, bubble(360, 560, 0.1)), (0.085, bubble(560, 900, 0.12)), (0.17, bell(C6, 0.3, 0.35)))), 0.4),
    "screenshot": (mix((0, air(0.03, 0.9, 7000, 3000, 0.08, 8)), (0.065, air(0.055, 0.7, 5000, 1200, 0.08, 9)), (0, bubble(1500, 1100, 0.03, level=0.25))), 0.42),
    "trash": (mix((0, air(0.22, 0.6, 3000, 350, 0.15, 10)), (0.03, bubble(380, 140, 0.16, level=0.55))), 0.38),
    "copy": (mix((0, bubble(780, 1050, 0.045)), (0.05, bubble(1040, 1400, 0.055, level=0.75))), 0.3),
    "drop": (mix((0, bubble(420, 190, 0.09, sweep=0.2, shape=0.22)), (0, air(0.04, 0.2, 1800, 600, 0.1, 11))), 0.4),
    "volume": (bubble(540, 760, 0.075, shape=0.25), 0.5),
    "plug-in": (room(mix((0, bubble(440, 660, 0.1)), (0.09, bubble(660, 1000, 0.16)))), 0.4),
    "unplug": (mix((0, bubble(760, 500, 0.1)), (0.09, bubble(500, 330, 0.15))), 0.36),
    "startup": (room(mix((0, bell(C5, 0.7, 0.45, 0.45, 0.02)), (0.11, bell(G5, 0.7, 0.4, 0.45, 0.02)), (0.22, bell(D6, 0.75, 0.36, 0.45, 0.02)), (0.34, bell(E6, 0.85, 0.34, 0.45, 0.02)), (0, bubble(180, 262, 0.5, level=0.25, sweep=0.6, attack=0.05, shape=0.5))), 0.11, 0.22, 3), 0.5),
}

if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, (samples, peak) in SOUNDS.items():
        write(name, samples, peak)
    total = sum(os.path.getsize(os.path.join(OUT, n + ".wav")) for n in SOUNDS)
    print(f"{len(SOUNDS)} sounds, {total // 1024} KB")
