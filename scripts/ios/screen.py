"""Reads a simulator screenshot saved as BMP, for smoke.sh.

    python3 -I screen.py <shot.bmp> [<previous.bmp>]

Prints `blank` when one color fills the screen below the status bar (no bars, no content: the
app has not drawn), else `content`, followed by `settled` when it matches the previous shot
closely enough that only a ticking label can differ, else `moving`.
"""

import struct
import sys

# A grid of samples, enough to see bars and rows, few enough to stay instant.
COLUMNS, ROWS = 64, 140
# The status bar and the home indicator are the system's, drawn whether or not the app has.
TOP, BOTTOM = 0.07, 0.97
BLANK = 0.985
# Cells that may differ between settled shots: a timer's digits, a caret.
SETTLED = 0.02


def samples(path):
    with open(path, "rb") as file:
        data = file.read()
    if data[:2] != b"BM":
        sys.exit(f"screen: {path} is not a BMP")
    offset = struct.unpack_from("<I", data, 10)[0]
    width, height = struct.unpack_from("<ii", data, 18)
    bits = struct.unpack_from("<H", data, 28)[0]
    if bits not in (24, 32):
        sys.exit(f"screen: {path} has {bits} bits per pixel")
    step = bits // 8
    stride = (width * step + 3) & ~3
    bottom_up = height > 0
    height = abs(height)
    grid = []
    for r in range(ROWS):
        y = int(height * (TOP + (BOTTOM - TOP) * (r + 0.5) / ROWS))
        row = height - 1 - y if bottom_up else y
        for c in range(COLUMNS):
            x = int(width * (c + 0.5) / COLUMNS)
            at = offset + row * stride + x * step
            b, g, r_ = data[at], data[at + 1], data[at + 2]
            grid.append((r_, g, b))
    return grid


def blank(grid):
    counts = {}
    for r, g, b in grid:
        key = (r >> 3, g >> 3, b >> 3)
        counts[key] = counts.get(key, 0) + 1
    return max(counts.values()) / len(grid) >= BLANK


def settled(grid, previous):
    if previous is None or len(previous) != len(grid):
        return False
    differ = sum(
        1
        for a, b in zip(grid, previous)
        if max(abs(a[0] - b[0]), abs(a[1] - b[1]), abs(a[2] - b[2])) > 24
    )
    return differ / len(grid) <= SETTLED


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    grid = samples(sys.argv[1])
    previous = samples(sys.argv[2]) if len(sys.argv) == 3 else None
    state = "blank" if blank(grid) else "content"
    motion = "settled" if settled(grid, previous) else "moving"
    print(state, motion)


if __name__ == "__main__":
    main()
