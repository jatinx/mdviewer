#!/usr/bin/env python3
"""Turn a QuickLook-rendered icon PNG (opaque, white corners) into a properly
transparent one: alpha = anti-aliased coverage of the icon's rounded square,
edge pixels recoloured with the background gradient. No third-party modules.

usage: make-icons.py <in.png> <out.png>
"""
import math, struct, sys, zlib

X0, Y0, SIZE, R = 100, 100, 824, 185          # rounded square in icon.svg
TOP, BOT = (0x3A, 0x4A, 0x66), (0x1F, 0x27, 0x37)  # gradient stops in icon.svg


def read_png(path):
    data = open(path, "rb").read()
    pos, idat = 8, b""
    while pos < len(data):
        n = struct.unpack(">I", data[pos:pos + 4])[0]
        kind, body = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", body[:10])
            assert depth == 8 and ctype == 6, "expected 8-bit RGBA"
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    raw, bpp, stride = zlib.decompress(idat), 4, w * 4
    out, prev = bytearray(), bytearray(stride)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + b) & 255
            elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c; pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        out += line; prev = line
    return w, h, out


def write_png(path, w, h, px):
    raw = b"".join(b"\x00" + bytes(px[y * w * 4:(y + 1) * w * 4]) for y in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                           + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def coverage(px, py):
    """Signed-distance based coverage of the rounded square at pixel centre."""
    cx = min(max(px, X0 + R), X0 + SIZE - R)
    cy = min(max(py, Y0 + R), Y0 + SIZE - R)
    dist = math.hypot(px - cx, py - cy) - R      # >0 outside
    return min(max(0.5 - dist, 0.0), 1.0)


def main():
    w, h, px = read_png(sys.argv[1])
    s = w / 1024.0
    for y in range(h):
        t = min(max((y / s - Y0) / SIZE, 0.0), 1.0)
        bg = [round(TOP[i] + (BOT[i] - TOP[i]) * t) for i in range(3)]
        for x in range(w):
            cov = coverage((x + 0.5) / s, (y + 0.5) / s)
            i = (y * w + x) * 4
            if cov < 1.0:
                px[i:i + 3] = bytes(bg)
            px[i + 3] = round(cov * 255)
    write_png(sys.argv[2], w, h, px)


if __name__ == "__main__":
    main()
