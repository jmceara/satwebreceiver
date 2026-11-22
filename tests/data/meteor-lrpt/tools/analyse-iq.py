# SPDX-License-Identifier: GPL-3.0-or-later
"""Measures the modulation of a Meteor LRPT IQ recording (task 288).

Reads a WAV file of 16-bit stereo PCM (I left, Q right) and prints, for three windows of 2^19
samples (at 1/8, 1/2 and 7/8 of the file):

- the strongest line of the 4th power of the signal: a single strong line at four times the
  carrier offset means QPSK (OQPSK, with Q delayed half a symbol, does not give one);
- the line of |x|^2 at the symbol rate.

Usage: python analyse-iq.py <file.wav> [sample_rate]   (needs numpy; outside the build)
"""

import struct
import sys

import numpy as np


def wav_data(path):
    """Offset and length of the data chunk; checks 16-bit stereo PCM."""
    with open(path, "rb") as f:
        head = f.read(4096)
    if head[:4] != b"RIFF" or head[8:12] != b"WAVE":
        raise SystemExit("not a RIFF/WAVE file")
    i = 12
    rate = None
    while i + 8 <= len(head):
        cid, size = head[i:i + 4], struct.unpack("<I", head[i + 4:i + 8])[0]
        if cid == b"fmt ":
            fmt, channels, rate, _, _, bits = struct.unpack("<HHIIHH", head[i + 8:i + 24])
            if (fmt, channels, bits) != (1, 2, 16):
                raise SystemExit("expected 16-bit stereo PCM")
        if cid == b"data":
            return i + 8, size, rate
        i += 8 + size + (size & 1)
    raise SystemExit("no data chunk")


def main():
    path = sys.argv[1]
    offset, size, rate = wav_data(path)
    fs = float(sys.argv[2]) if len(sys.argv) > 2 else float(rate)
    raw = np.memmap(path, dtype="<i2", mode="r", offset=offset, shape=(size // 2,))
    x = raw[0::2].astype(np.float32) + 1j * raw[1::2].astype(np.float32)
    n = len(x)
    print(f"samples {n}, rate {fs:.0f}, seconds {n / fs:.3f}")
    window = 1 << 19
    for start in (n // 8, n // 2, 7 * n // 8):
        s = x[start:start + window]
        s = s / np.sqrt(np.mean(np.abs(s) ** 2))
        f = np.fft.fftfreq(len(s), 1 / fs)
        p4 = np.abs(np.fft.fft(s ** 4)) ** 2
        k4 = int(np.argmax(p4))
        m = np.abs(np.fft.fft(np.abs(s) ** 2 - 1)) ** 2
        m[:50] = 0
        m[-50:] = 0
        km = int(np.argmax(m))
        print(
            f"t={start / fs:6.1f} s  4th-power line {f[k4]:9.1f} Hz (carrier {f[k4] / 4:8.1f} Hz, "
            f"{p4[k4] / np.median(p4):6.0f} x median)  symbol-rate line {abs(f[km]):9.1f} Hz"
        )


if __name__ == "__main__":
    main()
