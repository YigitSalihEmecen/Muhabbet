import math, struct, sys, zlib

N = 1024
OUT = sys.argv[1]


def ss(a, b, x):
    t = min(1.0, max(0.0, (x - a) / (b - a)))
    return t * t * (3 - 2 * t)


def env(rx, ry, rz):
    ca, sa = math.cos(0.42), math.sin(0.42)
    ry, rz = ry * ca + rz * sa, rz * ca - ry * sa
    if ry > 0:
        v = 0.30 + 0.70 * ry ** 0.55
    else:
        v = 0.05 + 0.55 * (-ry) ** 1.3
    v *= 1 - 0.9 * math.exp(-((ry + 0.01) / 0.05) ** 2)
    v *= 1 - 0.55 * ss(0.45, 0.95, abs(rx))
    sx = (rx + 0.42) / 0.11
    sy = (ry - 0.55) / 0.32
    v += 0.9 * math.exp(-sx ** 6 - sy ** 6)
    sx = (rx - 0.5) / 0.06
    sy = (ry - 0.45) / 0.22
    v += 0.5 * math.exp(-sx ** 6 - sy ** 6)
    v += 0.18 * math.exp(-((ry + 0.35) / 0.18) ** 2) * (1 - ss(0.3, 0.8, abs(rx)))
    return min(1.0, max(0.0, v))


R0 = 186.0
HALF = 412.0
CX, CY, SR = 512.0, 492.0, 292.0
rows = []
for py in range(N):
    row = bytearray([0])
    for px in range(N):
        x, y = px + 0.5, py + 0.5
        qx, qy = max(abs(x - 512) - (HALF - R0), 0), max(abs(y - 512) - (HALF - R0), 0)
        dsq = math.hypot(qx, qy) - R0
        a_bg = 1 - ss(-0.8, 0.8, dsq)
        if a_bg <= 0:
            row += b"\0\0\0\0"
            continue
        t = (y - 100) / 824
        bg = 0.115 - 0.085 * t
        bg += 0.05 * math.exp(-(((x - 512) / 360) ** 2 + ((y - 230) / 260) ** 2))
        rim = math.exp(-((dsq + 2.0) / 1.2) ** 2) * ss(560, 120, y)
        bg += 0.22 * rim
        sh = math.exp(-(((x - CX) / (SR * 0.9)) ** 2 + ((y - (CY + SR * 0.93)) / (SR * 0.16)) ** 2))
        bg *= 1 - 0.7 * sh
        nx, ny = (x - CX) / SR, -(y - CY) / SR
        r2 = nx * nx + ny * ny
        cover = 1 - ss(1 - 1.4 / SR, 1 + 1.4 / SR, math.sqrt(r2))
        v = bg
        if cover > 0:
            nz = math.sqrt(max(0.0, 1 - min(r2, 1.0)))
            rx, ry, rz = 2 * nz * nx, 2 * nz * ny, 2 * nz * nz - 1
            c = env(rx, ry, rz)
            c *= 0.55 + 0.45 * nz ** 0.5
            v = v * (1 - cover) + c * cover
        g = int(max(0, min(255, round(255 * v ** (1 / 1.12)))))
        row += bytes((g, g, g, int(255 * a_bg)))
    rows.append(bytes(row))

raw = b"".join(rows)
def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
open(OUT, "wb").write(png)
