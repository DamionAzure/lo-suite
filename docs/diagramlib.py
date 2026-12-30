"""Draws the lo-suite diagrams from short descriptions. Needs only Python.

A spec file calls `part()` once and then any of `graph`, `flow`, `modules`, `sequence` and `table`.
Layout and arrow routing are automatic. Every diagram names the source files it describes (`files`) and
some identifiers found in them (`symbols`), and both are checked against the code.
"""
import heapq
import itertools
import re
from html import escape
from pathlib import Path

BG, INK, GREY = "#F7F7F2", "#22303C", "#9AA0A6"
COLOR = {"client": "#4896BC", "service": "#76A77B", "data": "#506484", "external": "#CBB92E", "focus": "#F5614F"}
ROOT = Path(__file__).resolve().parent.parent

PARTS = {}          # key -> {"dir", "title", "about", "pages": [...], "covered": set}
PROBLEMS = []       # (part/diagram, message)
_current = None


def width_of(s, size=13, bold=False):
    narrow, wide = set("ijlI.,:;'|!()[] ft"), set("mwMW@%")
    units = sum(0.3 if c in narrow else 0.86 if c in wide else 0.68 if c.isupper() else 0.55 for c in s)
    return units * size * (1.08 if bold else 1.0)


def part(key, folder, title, about=""):
    """Starts a part of the suite. `folder` is relative to the repo root."""
    global _current
    _current = key
    if key in PARTS:  # a later spec adding more diagrams to the same part
        return
    PARTS[key] = {"dir": folder, "title": title, "about": about, "pages": [], "covered": set()}
    if not (ROOT / folder).is_dir():
        PROBLEMS.append((key, f"no folder {folder}"))


def sources(folder):
    """Every source file under a folder that a diagram ought to account for."""
    base = ROOT / folder
    out = []
    for p in base.rglob("*"):
        rel = p.relative_to(ROOT).as_posix()
        if p.suffix in (".rs", ".js", ".py") and not re.search(r"(^|/)(target|vendor|node_modules|gen|__pycache__)/", rel):
            out.append(rel)
    return sorted(out)


def _check(where, files, symbols):
    folder = ROOT / PARTS[_current]["dir"]
    found = []
    if not files:
        PROBLEMS.append((where, "no files listed"))
    for pattern in files:
        hits = [p for p in folder.glob(pattern) if p.is_file()]
        if not hits:
            PROBLEMS.append((where, f"no file matches {pattern} under {PARTS[_current]['dir']}"))
        found += hits
    text = "\n".join(p.read_text(errors="replace") for p in found)
    for s in symbols:
        if not re.search(r"(?<![A-Za-z0-9_])" + re.escape(s) + r"(?![A-Za-z0-9_])", text):
            PROBLEMS.append((where, f"`{s}` is not in the listed files"))
    PARTS[_current]["covered"].update(p.relative_to(ROOT).as_posix() for p in found)


class Svg:
    def __init__(self, name, title):
        self.name, self.title = name, title
        self.where = f"{_current}/{name}"
        self.back, self.lines, self.labels, self.front = [], [], [], []

    def problem(self, msg):
        PROBLEMS.append((self.where, msg))

    def text(self, x, y, s, size=13, bold=False, anchor="middle", color=INK, into=None):
        weight = ' font-weight="bold"' if bold else ""
        fill = f' fill="{color}"' if color != INK else ""
        (self.front if into is None else into).append(
            f'<text x="{x:g}" y="{y:g}" text-anchor="{anchor}" font-size="{size}"{weight}{fill}>{escape(s)}</text>')

    def box(self, x, y, w, h, title, sub=(), kind="service", shadow=False, round_=False, cylinder=False):
        c = COLOR[kind]
        if cylinder:
            self.front.append(f'<path d="M{x} {y+10}v{h-20}c0 14 {w} 14 {w} 0v-{h-20}" fill="#fff" stroke="{c}" stroke-width="3"/>')
            self.front.append(f'<ellipse cx="{x+w/2}" cy="{y+10}" rx="{w/2}" ry="10" fill="{c}"/>')
            head = 20
        else:
            rx = 16 if round_ else 0
            if shadow:
                self.front.append(f'<rect x="{x+6}" y="{y+6}" width="{w}" height="{h}" rx="{rx}" fill="{c}" opacity=".35"/>')
            self.front.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" fill="{c}"/>')
            self.front.append(f'<rect x="{x+2}" y="{y+10}" width="{w-4}" height="{h-12}" rx="{max(rx-4, 0)}" fill="#fff"/>')
            head = 10
        total = 18 + 16 * len(sub)
        top = y + head + (h - head - total) / 2 + 13
        self.text(x + w / 2, top, title, 16, True)
        for i, s in enumerate(sub):
            self.text(x + w / 2, top + 18 + 16 * i, s, 13)

    def legend(self, w, h, note, solid, dashed):
        y, x = h - 24, 40
        for label, dash in ((solid, ""), (dashed, ' stroke-dasharray="8 6"')):
            if label:
                self.front.append(f'<path d="M{x} {y}h40" stroke="{INK}" stroke-width="2.5"{dash}/>')
                self.text(x + 48, y + 5, label, anchor="start")
                x += 72 + width_of(label)
        if note:
            self.text(x, y + 5, note, anchor="start")
        return x + width_of(note or "") + 30

    def save(self, w, h, tradeoff):
        w = max(w, width_of(self.title, 24, True) + 80)
        if w > 1320:
            self.problem(f"{w:.0f}px wide: text gets small on a web page, use fewer columns")
        if not tradeoff:
            self.problem("no trade-off")
        svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:g} {h:g}" width="{w:g}" height="{h:g}" '
               f'font-family="Arial, sans-serif" fill="{INK}" text-anchor="middle">\n'
               f'<defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">'
               f'<path d="M0 0L10 5L0 10z" fill="{INK}"/></marker></defs>\n'
               f'<rect width="{w:g}" height="{h:g}" fill="{BG}"/>\n'
               f'<text x="40" y="42" text-anchor="start" font-size="24" font-weight="bold">{escape(self.title)}</text>\n'
               + "\n".join(self.back + self.lines + self.labels + self.front) + "\n</svg>\n")
        out = ROOT / "docs" / "reference" / _current
        out.mkdir(parents=True, exist_ok=True)
        (out / f"{self.name}.svg").write_text(svg)
        if any(p[0] == self.name for p in PARTS[_current]["pages"]):
            self.problem("two diagrams with this name")
        PARTS[_current]["pages"].append((self.name, self.title, tradeoff))


# ------------------------------------------------------------------ box-and-arrow diagrams

def N(id, col, row, title, *sub, kind="service", shadow=False, round_=False, cylinder=False):
    """A box at a grid position. Columns and rows count from 0; halves (0.5) are allowed."""
    return dict(id=id, col=col, row=row, title=title, sub=list(sub), kind=kind, shadow=shadow, round_=round_,
                cylinder=cylinder)


def E(a, b, label=None, dashed=False):
    return dict(a=a, b=b, label=label, dashed=dashed)


def G(label, *ids):
    """A labelled rectangle round some boxes."""
    return dict(label=label, ids=list(ids))


STEP = 10
DIRS = [(1, 0), (-1, 0), (0, 1), (0, -1)]


def _ports(b):
    """Where an arrow may leave or enter a box: (grid point just outside, point on the edge, outward direction)."""
    x, y, w, h = b
    out = []
    for f, cost in ((0.5, 0), (0.25, 6), (0.75, 6)):
        px, py = _snap(x + w * f), _snap(y + h * f)
        out.append(((px, y - STEP * 2), (px, y), 3, cost))
        out.append(((px, y + h + STEP * 2), (px, y + h), 2, cost))
        out.append(((x - STEP * 2, py), (x, py), 1, cost))
        out.append(((x + w + STEP * 2, py), (x + w, py), 0, cost))
    return out


def _snap(v):
    return int(round(v / STEP)) * STEP


def _route(a, b, boxes, used, bounds, taken):
    """Cheapest right-angled path from box `a` to box `b` that stays out of every box."""
    W, H = bounds
    blocked = set()
    for x, y, w, h in boxes:
        for gx in range(int(x - STEP), int(x + w + STEP) + 1, STEP):
            for gy in range(int(y - STEP), int(y + h + STEP) + 1, STEP):
                blocked.add((_snap(gx), _snap(gy)))
    goals = {}
    for g, edge, d, cost in _ports(b):
        goals[g] = (edge, d, cost + (20 if edge in taken else 0))
    queue, best, came = [], {}, {}
    tie = itertools.count()
    for start, edge, d, cost in _ports(a):
        if start in blocked:
            continue
        state = (start, d)
        best[state] = cost + (20 if edge in taken else 0)
        came[state] = (None, edge)
        heapq.heappush(queue, (best[state], next(tie), start, d))
    end = None
    while queue:
        cost, _, p, d = heapq.heappop(queue)
        if cost > best.get((p, d), 1e18):
            continue
        if p == "END":
            end = d
            break
        if p in goals:
            edge, out_dir, extra = goals[p]
            total = cost + extra + (0 if DIRS[d] == (-DIRS[out_dir][0], -DIRS[out_dir][1]) else 12)
            if total < best.get(("END", (p, d)), 1e18):
                best[("END", (p, d))] = total
                heapq.heappush(queue, (total, next(tie), "END", (p, d)))
        for nd, (dx, dy) in enumerate(DIRS):
            if DIRS[d] == (-dx, -dy):
                continue
            q = (p[0] + dx * STEP, p[1] + dy * STEP)
            if q in blocked or not (10 <= q[0] <= W and 50 <= q[1] <= H):
                continue
            step = 1 + (14 if nd != d else 0)
            axis = 0 if dy == 0 else 1
            here = used.get(q)
            if here:
                step += 12 if axis in here else 5      # running along another arrow, or crossing it
            for near in ((q[0] + dy * STEP, q[1] + dx * STEP), (q[0] - dy * STEP, q[1] - dx * STEP)):
                if axis in used.get(near, ()):
                    step += 2
            c = cost + step
            if c < best.get((q, nd), 1e18):
                best[(q, nd)] = c
                came[(q, nd)] = ((p, d), None)
                heapq.heappush(queue, (c, next(tie), q, nd))
    if end is None:
        return None
    points = [goals[end[0]][0]]
    state = end
    while state:
        prev, edge = came[state]
        points.append(state[0])
        if edge:
            points.append(edge)
        state = prev
    points.reverse()
    taken.update((points[0], points[-1]))
    for (x1, y1), (x2, y2) in zip(points, points[1:]):
        axis = 0 if y1 == y2 else 1
        n = max(1, int(max(abs(x2 - x1), abs(y2 - y1)) // STEP))
        for i in range(n + 1):
            used.setdefault((_snap(x1 + (x2 - x1) * i / n), _snap(y1 + (y2 - y1) * i / n)), set()).add(axis)
    # keep only the corners
    slim = [points[0]]
    for prev, p, nxt in zip(points, points[1:], points[2:]):
        if not ((prev[0] == p[0] == nxt[0]) or (prev[1] == p[1] == nxt[1])):
            slim.append(p)
    slim.append(points[-1])
    return slim


def _hits(r, s):
    return r[0] < s[0] + s[2] and s[0] < r[0] + r[2] and r[1] < s[1] + s[3] and s[1] < r[1] + r[3]


def _place_label(svg, label, path, obstacles, others, W):
    """Puts a label beside its arrow where it covers nothing else."""
    wide = width_of(label) + 8
    segments = sorted(zip(path, path[1:]), key=lambda s: -(abs(s[0][0] - s[1][0]) + abs(s[0][1] - s[1][1])))
    lines = [(min(a[0], b[0]) - 2, min(a[1], b[1]) - 2, abs(a[0] - b[0]) + 4, abs(a[1] - b[1]) + 4)
             for p in others for a, b in zip(p, p[1:])]
    fallback = None
    for strict in (True, False):
        for (x1, y1), (x2, y2) in segments:
            for f in (0.5, 0.35, 0.65, 0.2, 0.8, 0.1, 0.9):
                cx, cy = x1 + (x2 - x1) * f, y1 + (y2 - y1) * f
                if y1 == y2:
                    spots = [(cx - wide / 2, cy - 19), (cx - wide / 2, cy + 4), (cx - wide / 2, cy - 8)]
                else:
                    spots = [(cx - wide / 2, cy - 8), (cx + 5, cy - 8), (cx - wide - 5, cy - 8)]
                for left, top in spots:
                    r = (left, top, wide, 16)
                    fallback = fallback or r
                    if left < 4 or left + wide > W - 4 or any(_hits(r, o) for o in obstacles):
                        continue
                    if strict and any(_hits(r, l) for l in lines):
                        continue
                    return r
    svg.problem(f"label '{label}' could not be placed clear of everything: shorten it or spread the boxes out")
    return fallback


def graph(name, title, nodes, edges=(), groups=(), *, tradeoff, files, symbols=(), solid="Call", dashed=None,
          note="", gap_x=None, gap_y=None):
    svg = Svg(name, title)
    _check(svg.where, files, symbols)
    if dashed is None and any(e["dashed"] for e in edges):
        svg.problem("dashed arrows need a `dashed=` legend")
    ids = [n["id"] for n in nodes]
    if len(set(ids)) != len(ids):
        svg.problem("two boxes share an id")
    if sum(n["kind"] == "focus" for n in nodes) > 1:
        svg.problem("more than one focus box")
    for n in nodes:
        if len(n["sub"]) > 3:
            svg.problem(f"box {n['id']} has more than 3 lines of small text")
    bw = max([170] + [width_of(n["title"], 16, True) + 28 for n in nodes]
             + [width_of(s) + 24 for n in nodes for s in n["sub"]])
    bw = _snap(min(bw, 300) + 5)
    for n in nodes:
        if width_of(n["title"], 16, True) + 12 > bw or any(width_of(s) + 10 > bw for s in n["sub"]):
            svg.problem(f"text too long for box {n['id']}: shorten it or break it into two lines")
    bh = _snap(max(70, 44 + 16 * max(len(n["sub"]) for n in nodes)) + 5)
    longest = max([0] + [width_of(e["label"]) for e in edges if e["label"]])
    gx = gap_x or _snap(min(200, max(70, longest + 36)))
    gy = gap_y or (80 if edges else 30)
    if groups:
        gy, gx = max(gy, 90), max(gx, 70)
    left, top = 70, 100 if groups else 90
    place = {}
    for n in nodes:
        place[n["id"]] = (_snap(left + n["col"] * (bw + gx)), _snap(top + n["row"] * (bh + gy)), bw, bh)
    for i, a in enumerate(nodes):
        for b in nodes[i + 1:]:
            ra, rb = place[a["id"]], place[b["id"]]
            if _hits(ra, rb):
                svg.problem(f"boxes {a['id']} and {b['id']} overlap")
    W = max(x + w for x, y, w, h in place.values()) + 70
    H = max(y + h for x, y, w, h in place.values()) + 60

    header_blocks = []
    for g in groups:
        missing = [i for i in g["ids"] if i not in place]
        if missing:
            svg.problem(f"group '{g['label']}' names unknown boxes {missing}")
        rects = [place[i] for i in g["ids"] if i in place]
        if not rects:
            continue
        x1 = min(r[0] for r in rects) - 22
        y1 = min(r[1] for r in rects) - 34
        x2 = max(r[0] + r[2] for r in rects) + 22
        y2 = max(r[1] + r[3] for r in rects) + 20
        x2 = max(x2, x1 + width_of(g["label"], 14, True) + 28)
        for n in nodes:
            if n["id"] not in g["ids"] and _hits((x1, y1, x2 - x1, y2 - y1), place[n["id"]]):
                svg.problem(f"group '{g['label']}' overlaps box {n['id']}, which is not in it")
        svg.back.append(f'<rect x="{x1}" y="{y1}" width="{x2-x1}" height="{y2-y1}" fill="none" stroke="{GREY}" stroke-width="2"/>')
        svg.text(x1 + 10, y1 + 18, g["label"], 14, True, "start", into=svg.back)
        header_blocks.append((x1 + 6, y1 + 4, width_of(g["label"], 14, True) + 10, 20))
        W, H = max(W, x2 + 60), max(H, y2 + 40)

    used, taken, paths = {}, set(), []
    boxes = list(place.values())
    order = sorted(edges, key=lambda e: _span(place, e))
    for e in order:
        if e["a"] not in place or e["b"] not in place or e["a"] == e["b"]:
            svg.problem(f"bad arrow {e['a']} -> {e['b']}")
            continue
        path = _route(place[e["a"]], place[e["b"]], boxes, used, (W - 10, H - 10), taken)
        if path is None:
            svg.problem(f"no way to draw {e['a']} -> {e['b']}")
            continue
        paths.append((e, path))
        d = "M" + " L".join(f"{x:g} {y:g}" for x, y in path)
        extra = ' stroke-dasharray="8 6"' if e["dashed"] else ""
        svg.lines.append(f'<path d="{d}" fill="none" stroke="{INK}" stroke-width="2.2"{extra} marker-end="url(#a)"/>')
    obstacles = boxes + header_blocks
    obstacles = list(obstacles)
    for e, path in paths:
        if not e["label"]:
            continue
        r = _place_label(svg, e["label"], path, obstacles, [p for _, p in paths if p is not path], W)
        obstacles.append(r)
        svg.labels.append(f'<rect x="{r[0]:g}" y="{r[1]:g}" width="{r[2]:g}" height="16" fill="{BG}"/>')
        svg.text(r[0] + r[2] / 2, r[1] + 12, e["label"], into=svg.labels)
    for n in nodes:
        x, y, w, h = place[n["id"]]
        svg.box(x, y, w, h, n["title"], n["sub"], n["kind"], n["shadow"], n["round_"], n["cylinder"])
    H += 40
    W = max(W, svg.legend(W, H, note, solid if edges else None, dashed))
    svg.save(_snap(W), _snap(H), tradeoff)


def _span(place, e):
    a, b = place.get(e["a"]), place.get(e["b"])
    return abs(a[0] - b[0]) + abs(a[1] - b[1]) if a and b else 0


# ------------------------------------------------------------------ the other shapes

def flow(name, title, steps, *, tradeoff, files, symbols=(), per_row=3, focus=None, note="", round_=False):
    """Numbered steps that snake left to right, then right to left. `steps` is [(title, small text...), ...]."""
    nodes, edges = [], []
    for i, s in enumerate(steps):
        row, col = divmod(i, per_row)
        if row % 2:
            col = per_row - 1 - col
        nodes.append(N(str(i), col, row, s[0], *s[1:], kind="focus" if i == focus else "service", round_=round_))
        if i:
            edges.append(E(str(i - 1), str(i)))
    graph(name, title, nodes, edges, tradeoff=tradeoff, files=files, symbols=symbols, solid="Then", note=note,
          gap_x=60, gap_y=60)


def modules(name, title, groups, *, tradeoff, files, symbols=(), cols=4, focus=None, note="", kind="service"):
    """A map of the pieces, with no arrows. `groups` is [(label, [(name, what it does[, more]), ...]), ...]."""
    svg = Svg(name, title)
    _check(svg.where, files, symbols)
    cells = [c for _, members in groups for c in members]
    bw = max([190] + [width_of(c[0], 16, True) + 28 for c in cells] + [width_of(s) + 24 for c in cells for s in c[1:]])
    bw = _snap(min(bw, 300) + 5)
    cols = min(cols, max(len(m) for _, m in groups))
    bh = _snap(max(70, 44 + 16 * max(len(c) - 1 for c in cells)) + 5)
    y, gap, W = 70, 20, 40 + cols * (bw + 20) + 40
    for label, members in groups:
        rows = (len(members) + cols - 1) // cols
        height = 36 + rows * (bh + gap)
        svg.back.append(f'<rect x="30" y="{y}" width="{W-60}" height="{height}" fill="none" stroke="{GREY}" stroke-width="2"/>')
        svg.text(42, y + 22, label, 14, True, "start", into=svg.back)
        for i, c in enumerate(members):
            r, k = divmod(i, cols)
            if width_of(c[0], 16, True) + 12 > bw or any(width_of(s) + 10 > bw for s in c[1:]):
                svg.problem(f"text too long in box '{c[0]}'")
            svg.box(50 + k * (bw + 20), y + 34 + r * (bh + gap), bw, bh, c[0], c[1:], "focus" if c[0] == focus else kind)
        y += height + 20
    H = y + 46
    W = max(W, svg.legend(W, H, note, None, None))
    svg.save(_snap(W), _snap(H), tradeoff)


def sequence(name, title, actors, messages, *, tradeoff, files, symbols=(), focus=None, note="",
             solid="Call or return", dashed=None):
    """Who says what to whom, in order. `messages` is [(from, to, text[, dashed]), ...]; from == to is a note to self."""
    svg = Svg(name, title)
    _check(svg.where, files, symbols)
    longest = max(width_of(m[2]) for m in messages)
    aw = _snap(max([120] + [width_of(a, 16, True) + 30 for a in actors]))
    gap = _snap(max(aw + 30, longest + 30))
    xs = {a: 40 + aw / 2 + i * gap for i, a in enumerate(actors)}
    W = 40 + aw + (len(actors) - 1) * gap + 40
    if any(m[0] == m[1] for m in messages):
        W += longest
    H = 140 + 42 * len(messages) + 60
    for a, x in xs.items():
        svg.back.append(f'<path d="M{x} 118V{H-56}" stroke="{GREY}" stroke-width="2"/>')
        svg.box(x - aw / 2, 68, aw, 50, a, (), "focus" if a == focus else "service")
    y = 156
    for m in messages:
        a, b, s = m[0], m[1], m[2]
        dash = len(m) > 3 and m[3]
        if a not in xs or b not in xs:
            svg.problem(f"unknown actor in {a} -> {b}")
            continue
        extra = ' stroke-dasharray="8 6"' if dash else ""
        if a == b:
            x = xs[a]
            svg.lines.append(f'<path d="M{x} {y-12}h28v18h-24" fill="none" stroke="{INK}" stroke-width="2.2"{extra} marker-end="url(#a)"/>')
            svg.text(x + 36, y, s, anchor="start")
        else:
            x1, x2 = xs[a], xs[b]
            svg.lines.append(f'<path d="M{x1} {y}H{x2}" fill="none" stroke="{INK}" stroke-width="2.2"{extra} marker-end="url(#a)"/>')
            wide = width_of(s) + 8
            mid = (min(x1, x2) + min(x1, x2) + gap) / 2
            svg.labels.append(f'<rect x="{mid-wide/2:g}" y="{y-20}" width="{wide:g}" height="16" fill="{BG}"/>')
            svg.text(mid, y - 8, s, into=svg.labels)
        y += 42
    if dashed is None and any(len(m) > 3 and m[3] for m in messages):
        svg.problem("dashed messages need a `dashed=` legend")
    W = max(W, svg.legend(W, H, note or "Time runs downward.", solid, dashed))
    svg.save(_snap(W), _snap(H), tradeoff)


def table(name, title, cols, rows, *, tradeoff, files, symbols=(), corner="", note=""):
    """`rows` is [(row label, [cell text per column]), ...]; empty cells stay blank."""
    svg = Svg(name, title)
    _check(svg.where, files, symbols)
    cw = _snap(max([90] + [width_of(c, 14, True) + 20 for c in cols] + [width_of(s) + 20 for _, r in rows for s in r]))
    lw = _snap(max([width_of(corner, 15, True)] + [width_of(l, 14, True) for l, _ in rows]) + 30)
    x0, y0, ch = 40 + lw, 100, 40
    W, H = x0 + cw * len(cols) + 40, y0 + ch * len(rows) + 70
    svg.text(40, y0 - 14, corner, 15, True, "start")
    for i, c in enumerate(cols):
        svg.text(x0 + cw * i + cw / 2, y0 - 14, c, 14, True)
    for r, (label, cells) in enumerate(rows):
        y = y0 + ch * r
        svg.text(40, y + ch / 2 + 5, label, 14, True, "start")
        if len(cells) != len(cols):
            svg.problem(f"row '{label}' has {len(cells)} cells for {len(cols)} columns")
        for i, s in enumerate(cells):
            x = x0 + cw * i
            fill = COLOR["service"] if s else "none"
            svg.front.append(f'<rect x="{x+2}" y="{y+2}" width="{cw-4}" height="{ch-4}" fill="{fill}" opacity=".25"/>')
            svg.front.append(f'<rect x="{x+2}" y="{y+2}" width="{cw-4}" height="{ch-4}" fill="none" stroke="{GREY}"/>')
            if s:
                svg.text(x + cw / 2, y + ch / 2 + 5, s)
    W = max(W, svg.legend(W, H, note, None, None))
    svg.save(_snap(W), _snap(H), tradeoff)
