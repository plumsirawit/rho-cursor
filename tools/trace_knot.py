#!/usr/bin/env python3
"""Traces the resting ρ knot out of rho-prototype.svg into src/knot.rs.

The body is one ribbon, but the drawing stores it as overlapping pieces (neck, two coils,
tail). This walks the two edges of the whole ribbon, bridges the parts hidden under
crossings, and samples centre, half-width and belly at even steps.

Run it from the repository root after changing the body in the SVG. It relies on the paths'
ids and segment order, so check the result with `rho-cursor sheet` afterwards.
"""
import re
import xml.etree.ElementTree as ET
import numpy as np

N = 160
root = ET.parse("rho-prototype.svg").getroot()
D = {e.get("id"): e.get("d") for e in root.iter() if e.get("d")}


def segments(d):
    """Absolute sampled points of every segment, one array per segment."""
    tok = re.findall(r"[a-zA-Z]|-?\d*\.?\d+(?:e-?\d+)?", d)
    out, i, cur, start, cmd = [], 0, np.zeros(2), np.zeros(2), ""
    t = np.linspace(0, 1, 60)[:, None]
    while i < len(tok):
        if tok[i].isalpha():
            cmd = tok[i]
            i += 1
        if cmd in "zZ":
            out.append(cur + (start - cur) * t)
            cur = start
            continue
        n = {"m": 1, "l": 1, "q": 2, "c": 3}[cmd.lower()]
        p = np.array([float(v) for v in tok[i : i + 2 * n]]).reshape(n, 2) + (cur if cmd.islower() else 0)
        i += 2 * n
        if cmd in "mM":
            start, cmd = p[0], "l" if cmd == "m" else "L"
        elif n == 1:
            out.append(cur + (p[0] - cur) * t)
        elif n == 2:
            out.append((1 - t) ** 2 * cur + 2 * t * (1 - t) * p[0] + t**2 * p[1])
        else:
            out.append((1 - t) ** 3 * cur + 3 * t * (1 - t) ** 2 * p[0] + 3 * t**2 * (1 - t) * p[1] + t**3 * p[2])
        cur = p[-1]
    return out


neck, left, right, tail = (segments(D[k]) for k in ("path44", "path28", "path33", "path24"))
back = lambda s: s[::-1]
join = lambda *s: np.vstack(s)
# Travelling from head to tail: the visible stretches of the right-hand and left-hand edge.
RIGHT = [join(*neck[0:3]), join(*left[5:8]), join(*right[5:9]), join(back(tail[2]), back(tail[1]))]
LEFT = [
    join(back(neck[7]), back(neck[6]), back(neck[5])),
    join(*(back(left[i]) for i in (3, 2, 1, 0))),
    join(*(back(right[i]) for i in (3, 2, 1, 0))),
    tail[0],
]


def arc(p):
    return np.r_[0, np.cumsum(np.hypot(*np.diff(p, axis=0).T))]


def resample(p, n):
    a = arc(p)
    keep = np.r_[True, np.diff(a) > 1e-9]
    t = np.linspace(0, a[-1], n)
    return np.c_[np.interp(t, a[keep], p[keep, 0]), np.interp(t, a[keep], p[keep, 1])]


def bridge(a, b, n=60):
    """A smooth hidden stretch from the end of a to the start of b."""
    t = np.linspace(0, 1, n)[:, None]
    d = np.hypot(*(b[0] - a[-1]))
    unit = lambda v: v / np.hypot(*v)
    m0, m1 = unit(a[-1] - a[-6]) * d, unit(b[5] - b[0]) * d
    return (2 * t**3 - 3 * t**2 + 1) * a[-1] + (t**3 - 2 * t**2 + t) * m0 + (3 * t**2 - 2 * t**3) * b[0] + (t**3 - t**2) * m1


def whole(parts, n=200):
    out = []
    for i, p in enumerate(parts):
        out.append(resample(p, n))
        if i + 1 < len(parts):
            out.append(resample(bridge(p, parts[i + 1]), n // 4))
    return np.vstack(out)


def smooth(v, sigma):
    r = int(3 * sigma) + 1
    k = np.exp(-0.5 * (np.arange(-r, r + 1) / sigma) ** 2)
    k /= k.sum()
    pad = lambda c: np.convolve(np.r_[2 * c[0] - c[r:0:-1], c, 2 * c[-1] - c[-2 : -r - 2 : -1]], k, "valid")
    return np.column_stack([pad(c) for c in v.T]) if v.ndim == 2 else pad(v)


def hit(o, d, edge, near, span):
    """Distance from o along d to the edge, looking only near index `near`."""
    lo, hi = max(0, near - span), min(len(edge) - 1, near + span)
    a, e = edge[lo:hi], np.diff(edge[lo : hi + 1], axis=0)
    den = d[0] * e[:, 1] - d[1] * e[:, 0]
    with np.errstate(all="ignore"):
        w = a - o
        t = (w[:, 0] * e[:, 1] - w[:, 1] * e[:, 0]) / den
        u = (w[:, 0] * d[1] - w[:, 1] * d[0]) / den
    ok = (u >= 0) & (u <= 1) & (t > 0) & (t < 90)
    return (t[ok].min(), lo + int(np.flatnonzero(ok)[t[ok].argmin()])) if ok.any() else (None, near)


R, L = whole(RIGHT), whole(LEFT)
centre = resample(smooth((R + L) / 2, 8), N + 1)
tip = tail[0][-1]
for step in range(60):
    tan = np.gradient(smooth(centre, 1.5), axis=0)
    nor = np.c_[-tan[:, 1], tan[:, 0]] / np.hypot(*tan.T)[:, None]  # right-hand side, y down
    r, l = np.full(N + 1, np.nan), np.full(N + 1, np.nan)
    for i in range(N + 1):
        k = lambda e: int(np.argmin(np.hypot(*(e[(j0 := int(max(0, (i / N - 0.12) * len(e)))) : int((i / N + 0.12) * len(e)) + 1] - centre[i]).T))) + j0
        # Only edges that are really drawn count; bridges are every fifth stretch of `whole`.
        (a, ka), (b, kb) = hit(centre[i], nor[i], R, k(R), 60), hit(centre[i], -nor[i], L, k(L), 60)
        r[i] = a if a and ka % 250 < 200 else np.nan
        l[i] = b if b and kb % 250 < 200 else np.nan
    ix = np.arange(N + 1)
    good = ~np.isnan(r + l)
    # Width carries on smoothly through hidden stretches; where one edge shows, stay true to it.
    half = np.interp(ix, ix[good], (r + l)[good] / 2)
    r, l = np.where(np.isnan(r), np.where(np.isnan(l), half, 2 * half - l), r), np.where(np.isnan(l), np.where(np.isnan(r), half, 2 * half - r), l)
    centre = centre + nor * ((r - l) / 2)[:, None] * 0.5
    centre[-1] = tip
    centre = resample(smooth(centre, 1.2), N + 1)
half = np.clip(smooth(half, 1.2), 0.4, None)
half[-1] = 0.4
tan = np.gradient(centre, axis=0)
nor = np.c_[-tan[:, 1], tan[:, 0]] / np.hypot(*tan.T)[:, None]


def inside(pts, d):
    """Even-odd test against a path that may have several closed parts."""
    out = np.zeros(len(pts), bool)
    for part in re.findall(r"[mM][^zZ]*[zZ]", d):
        poly = np.vstack(segments(part))
        a, b = poly, np.roll(poly, -1, axis=0)
        for i, (x, y) in enumerate(pts):
            c = (a[:, 1] > y) != (b[:, 1] > y)
            out[i] ^= bool((x < a[c, 0] + (y - a[c, 1]) / (b[c, 1] - a[c, 1]) * (b[c, 0] - a[c, 0])).sum() % 2)
    return out


def absolute(d):
    """Later subpaths start relative to the previous one; pin them down."""
    pieces, cur = [], np.zeros(2)
    for part in re.findall(r"[mM][^zZ]*[zZ]", d):
        x, y = map(float, re.findall(r"-?\d*\.?\d+", part)[:2])
        cur = np.array([x, y]) + (cur if part[0] == "m" else 0)
        body = re.sub(r"^[mM]\s*-?\d*\.?\d+[ ,]+-?\d*\.?\d+", "", part)
        pieces.append(f"m {cur[0]},{cur[1]} {body}")
    return " ".join(pieces)


# Belly bands as fractions of the half-width: -1 = left edge, +1 = right edge. Two slots, so
# one band can taper off at one edge while the next begins at the other, as drawn.
u = np.linspace(-0.99, 0.99, 100)
A, B = np.full((N + 1, 2), np.nan), np.full((N + 1, 2), np.nan)
at = lambda x, y, a, b: a + int(np.argmin(np.hypot(*(centre[a:b] - [x, y]).T)))
paws, dive = at(275, 300, 5, 30), at(388, 405, 20, 45)
west, east = at(330, 370, 70, 95), at(385, 372, 75, 100)
strand, rise = at(400, 520, 110, 135), at(360, 350, 130, 150)
for i in range(N + 1):
    if dive < i < dive + 9 or west < i < east or rise - 4 < i < rise + 4:
        continue  # hidden: filled in below
    ids = ["path41", "path42"] if i <= dive else ["path26"] if i <= west else ["path31"] if i < rise else ["path22"]
    A[i], B[i] = (-1, -1), (1, 1)
    for name in ids:
        on = inside(centre[i] + nor[i] * (u * half[i])[:, None], absolute(D[name]))
        edge = np.flatnonzero(np.diff(np.r_[0, on.astype(int), 0]))
        for lo, hi in zip(edge[::2], edge[1::2]):
            if hi - lo < 4:
                continue
            # The cream stops under the outline's inner rim; take it all the way to the edge.
            run = np.array([-1 if u[lo] < -0.72 else u[lo], 1 if u[hi - 1] > 0.72 else u[hi - 1]])
            slot = A if name == "path41" or strand <= i < rise else B if name in ("path42", "path22") else A if run.mean() < 0 else B
            slot[i] = run
# On the rising strand the drawing hides the end of the band in a fold. Let it lean over to the
# right edge instead and slip under the neck, where the tail's belly picks it up.
full = max(i for i in range(strand, rise) if A[i, 1] - A[i, 0] > 0.45)
A[full + 1 : rise + 4] = np.nan
A[rise - 4] = (0.3, 1)
ix = np.arange(N + 1)
for s in (A, B):
    for c in range(2):
        ok = ~np.isnan(s[:, c])
        s[:, c] = np.clip(smooth(np.interp(ix, ix[ok], s[ok, c]), 1.0), -1, 1)

# The neck crosses the strand twice at once: over its upper part, under its lower part. The
# strand changes layer where its edge meets the neck's, so neither end is ever visible.
rim = centre + nor * half[:, None]
meet = 116 + int(np.argmin(np.hypot(*(rim[115:rise] - neck[3][-1]).T)))
under = at(345, 470, 30, 50)
cuts = [under, (west + east) // 2, at(500, 430, 90, 115), meet, rise]
row = lambda v: "(" + ", ".join(f"{x:.3f}".rstrip("0") + ("0" if f"{x:.3f}".rstrip("0")[-1] == "." else "") for x in v) + ")"
table = lambda name, ty, rows, doc: f"/// {doc}\npub const {name}: [{ty}; {N + 1}] = [\n" + "".join("    " + ", ".join(rows[i : i + 6]) + ",\n" for i in range(0, N + 1, 6)) + "];\n"
with open("src/knot.rs", "w") as f:
    f.write("//! Generated by tools/trace_knot.py from rho-prototype.svg. Do not edit by hand.\n\n")
    f.write(f"/// Ribbon segments.\npub const N: usize = {N};\n/// Sample indices where the knot changes layer: neck, left loop, right loop,\n/// strand over the neck, strand under the neck, tail.\npub const CUT: [usize; 5] = {cuts};\n")
    f.write(table("CENTRE", "(f32, f32)", [row(p) for p in centre], "Centreline from head to tail, evenly spaced, in prototype coordinates."))
    f.write(table("HALF", "f32", [row([h])[1:-1] for h in half], "Half-width, to the middle of the outline."))
    f.write(table("BELLY_A", "(f32, f32)", [row(p) for p in A], "Cream band that starts from the left edge, as fractions of the half-width."))
    f.write(table("BELLY_B", "(f32, f32)", [row(p) for p in B], "Cream band that starts from the right edge."))
print("samples", dict(paws=paws, cuts=cuts, full=full, west=west, east=east, strand=strand, rise=rise))
