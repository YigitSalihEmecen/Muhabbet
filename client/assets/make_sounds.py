"""Synthesises Muhabbet's UI sounds: struck metal, tactile clicks and a soft tonal layer.

Every sound is a few physical-ish layers mixed in stereo:
  - modal strikes: damped partials at a free plate's inharmonic ratios, each L/R detuned,
  - transients: band-passed noise bursts (the "click" of a key or a shutter),
  - a tonal bed: a quiet interval of soft tones with a slow shimmer,
  - a small Schroeder room.
Output: client/assets/sounds/*.wav (48 kHz, 16-bit stereo), peaks at -16 dBFS.
Run: python3 client/assets/make_sounds.py
"""

import os
import wave

import numpy as np

SR = 48_000
OUT = os.path.join(os.path.dirname(__file__), "sounds")
RNG = np.random.default_rng(7)
PLATE = [1.0, 2.756, 5.404, 8.933, 13.344, 18.64]
# Every ring, bed and tail is this much shorter than first voiced, so nothing lingers.
SHORT = 0.58


def t(dur):
    return np.arange(int(dur * SR)) / SR


def biquad_bp(x, f, q):
    w = 2 * np.pi * f / SR
    a = np.sin(w) / (2 * q)
    b0, b2, a0, a1, a2 = a, -a, 1 + a, -2 * np.cos(w), 1 - a
    y = np.zeros_like(x)
    x1 = x2 = y1 = y2 = 0.0
    for i, v in enumerate(x):
        o = (b0 * v + b2 * x2 - a1 * y1 - a2 * y2) / a0
        x2, x1, y2, y1 = x1, v, y1, o
        y[i] = o
    return y


def strike(f0, dur, decay, bright=1.0, detune=0.0015, partials=PLATE, gain=1.0):
    """A struck metal body: inharmonic partials, higher ones brighter at first and dying faster."""
    tt = t(dur)
    out = np.zeros((len(tt), 2))
    for k, r in enumerate(partials):
        f = f0 * r
        if f > SR * 0.45:
            break
        amp = gain * (bright ** k) / (1 + 0.6 * k)
        d = decay * SHORT / (1 + 0.9 * k)
        env = np.exp(-tt / d) * (1 - np.exp(-tt / 0.0015))
        ph = RNG.uniform(0, 2 * np.pi)
        for ch, sgn in enumerate((-1, 1)):
            out[:, ch] += amp * env * np.sin(2 * np.pi * f * (1 + sgn * detune * (k + 1)) * tt + ph)
    return out


def click(dur, f, q, decay, gain):
    n = RNG.standard_normal(int(dur * SR))
    y = biquad_bp(n, f, q) * np.exp(-t(dur) / decay)
    y /= np.abs(y).max() + 1e-9
    return np.stack([y * 0.9, np.roll(y, 9)], axis=1) * gain


def tone(freqs, dur, attack, decay, gain, shimmer=4.5):
    """A soft, warm tone: a few odd harmonics, slow vibrato, rounded envelope."""
    tt = t(dur)
    env = (1 - np.exp(-tt / attack)) * np.exp(-tt / (decay * SHORT))
    out = np.zeros((len(tt), 2))
    for i, f in enumerate(freqs):
        vib = 1 + 0.0025 * np.sin(2 * np.pi * shimmer * tt + i)
        for ch, pan in enumerate((0.8 - 0.25 * i, 0.55 + 0.25 * i)):
            ph = 2 * np.pi * f * vib * tt
            out[:, ch] += pan * env * (np.sin(ph) + 0.18 * np.sin(3 * ph) + 0.06 * np.sin(5 * ph))
    return out * gain / max(1, len(freqs))


def sweep(f_from, f_to, dur, gain):
    """Air moving past metal: noise through a resonant band that glides."""
    n = RNG.standard_normal(int(dur * SR))
    tt = t(dur)
    f = f_from * (f_to / f_from) ** (tt / dur)
    out = np.zeros_like(n)
    block = 256
    for s in range(0, len(n), block):
        out[s:s + block] = biquad_bp(n[s:s + block] if s == 0 else n[s - 64:s + block], f[s], 6.0)[-len(n[s:s + block]):]
    env = np.sin(np.pi * np.clip(tt / dur, 0, 1)) ** 2
    y = out * env
    y /= np.abs(y).max() + 1e-9
    return np.stack([y, np.roll(y, 23)], axis=1) * gain


def room(x, mix=0.16):
    """Schroeder reverb: four combs into two all-passes, per channel with offset delays."""
    out = np.zeros_like(x)
    for ch in range(2):
        s = x[:, ch]
        acc = np.zeros_like(s)
        for d, g in ((1557, 0.62), (1617, 0.61), (1491, 0.63), (1422, 0.64)):
            d += 23 * ch
            y = np.zeros(len(s) + d)
            for i in range(len(s)):
                y[i + d] = s[i] + g * y[i]
            acc += y[d:]
        for d, g in ((225, 0.7), (556, 0.7)):
            y = np.zeros_like(acc)
            buf = np.zeros(d)
            for i, v in enumerate(acc):
                bo = buf[i % d]
                o = -g * v + bo
                buf[i % d] = v + g * o
                y[i] = o
            acc = y
        out[:, ch] = acc
    return x + mix * out / (np.abs(out).max() + 1e-9) * np.abs(x).max()


def place(dst, src, at):
    i = int(at * SR)
    n = min(len(src), len(dst) - i)
    src = src[:n].copy()
    k = min(n, int(0.12 * SR))
    src[-k:] *= (np.cos(np.linspace(0, np.pi, k)) * 0.5 + 0.5)[:, None]
    dst[i:i + n] += src


def render(name, dur, layers, verb=0.16):
    dur *= SHORT + 0.08
    mix = np.zeros((int(dur * SR), 2))
    for at, sig in layers:
        place(mix, sig, at)
    mix = room(mix, verb)
    fade = int(0.04 * SR)
    mix[-fade:] *= np.linspace(1, 0, fade)[:, None]
    mix *= 10 ** (-16 / 20) / (np.abs(mix).max() + 1e-9)
    pcm = (np.clip(mix, -1, 1) * 32767).astype("<i2")
    with wave.open(os.path.join(OUT, f"{name}.wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(pcm.tobytes())
    print(f"{name}: {dur:.2f}s")


def main():
    os.makedirs(OUT, exist_ok=True)
    # Join: a key seats, then two strikes rise a fifth over a warm bed.
    render("join", 1.6, [
        (0.00, click(0.05, 2600, 1.4, 0.006, 0.55)),
        (0.01, strike(587.3, 1.4, 0.55, bright=0.62, gain=0.8)),
        (0.13, strike(880.0, 1.4, 0.7, bright=0.55, gain=0.75)),
        (0.05, tone([293.7, 440.0, 587.3], 1.4, 0.08, 0.45, 0.42)),
        (0.00, sweep(400, 2400, 0.35, 0.12)),
    ])
    # Leave: the same metal, falling and damped sooner, darker bed.
    render("leave", 1.4, [
        (0.00, click(0.05, 1500, 1.2, 0.008, 0.5)),
        (0.00, strike(698.5, 1.1, 0.4, bright=0.5, gain=0.75)),
        (0.12, strike(466.2, 1.2, 0.45, bright=0.45, gain=0.8)),
        (0.04, tone([233.1, 349.2], 1.2, 0.05, 0.3, 0.38)),
        (0.00, sweep(2000, 380, 0.3, 0.1)),
    ])
    # Camera on: a two-blade shutter, then a small bright ping.
    render("camera_on", 0.9, [
        (0.000, click(0.03, 4200, 2.5, 0.004, 0.7)),
        (0.045, click(0.03, 3100, 2.0, 0.005, 0.55)),
        (0.05, strike(1318.5, 0.8, 0.28, bright=0.5, gain=0.55)),
        (0.06, tone([659.3, 987.8], 0.7, 0.02, 0.18, 0.22)),
    ], verb=0.12)
    render("camera_off", 0.8, [
        (0.00, strike(987.8, 0.7, 0.22, bright=0.45, gain=0.5)),
        (0.05, click(0.03, 2800, 2.0, 0.005, 0.6)),
        (0.09, click(0.03, 2100, 2.0, 0.006, 0.5)),
        (0.03, tone([493.9], 0.6, 0.02, 0.14, 0.2)),
    ], verb=0.12)
    # Screen share: a metal plate sliding open over a rising shimmer.
    render("screen_on", 1.3, [
        (0.00, sweep(300, 3200, 0.45, 0.32)),
        (0.02, click(0.04, 1900, 1.5, 0.007, 0.35)),
        (0.30, strike(783.99, 1.0, 0.5, bright=0.6, gain=0.6)),
        (0.36, strike(1174.7, 0.9, 0.42, bright=0.55, gain=0.45)),
        (0.25, tone([392.0, 587.3, 784.0], 1.0, 0.06, 0.32, 0.32)),
    ])
    render("screen_off", 1.1, [
        (0.00, strike(1046.5, 0.8, 0.3, bright=0.5, gain=0.5)),
        (0.05, sweep(3000, 350, 0.42, 0.3)),
        (0.40, click(0.04, 1400, 1.3, 0.008, 0.4)),
        (0.02, tone([523.3, 392.0], 0.8, 0.03, 0.24, 0.28)),
    ])
    # Chat: a small glassy struck tine, quick and quiet.
    render("message", 0.7, [
        (0.00, click(0.02, 5200, 3.0, 0.003, 0.35)),
        (0.004, strike(1760.0, 0.6, 0.22, bright=0.42, gain=0.5, partials=[1.0, 2.756, 5.404])),
        (0.07, strike(2349.3, 0.55, 0.18, bright=0.38, gain=0.32, partials=[1.0, 2.756, 5.404])),
        (0.0, tone([880.0], 0.5, 0.01, 0.12, 0.12)),
    ], verb=0.14)
    render("send", 0.4, [
        (0.00, click(0.02, 3600, 2.2, 0.003, 0.45)),
        (0.005, strike(1567.98, 0.35, 0.09, bright=0.4, gain=0.35, partials=[1.0, 2.756])),
    ], verb=0.08)


if __name__ == "__main__":
    main()
