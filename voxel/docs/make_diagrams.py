#!/usr/bin/env python3
"""Writes every diagram in docs/diagrams, and DIAGRAMS.md. Needs only Python.

    python3 docs/make_diagrams.py            # from the voxel/ folder
"""
from html import escape
from pathlib import Path

DOCS = Path(__file__).resolve().parent
OUT = DOCS / "diagrams"
BG, INK, GREY = "#F7F7F2", "#22303C", "#9AA0A6"
COLOR = {"client": "#4896BC", "service": "#76A77B", "data": "#506484", "external": "#CBB92E", "focus": "#F5614F"}
PAGE = []   # (file, title, trade-off)


class Diagram:
    def __init__(self, name, title, width=900, height=600):
        self.name, self.title, self.w, self.h = name, title, width, height
        self.back, self.lines, self.front, self.labels = [], [], [], []

    def text(self, x, y, s, size=13, bold=False, anchor="middle", color=INK, into=None):
        weight = ' font-weight="bold"' if bold else ""
        fill = f' fill="{color}"' if color != INK else ""
        (self.front if into is None else into).append(
            f'<text x="{x:g}" y="{y:g}" text-anchor="{anchor}" font-size="{size}"{weight}{fill}>{escape(s)}</text>')

    def box(self, x, y, w, h, title, sub=(), kind="service", shadow=False, round_=False):
        c, rx = COLOR[kind], 16 if round_ else 0
        out = self.front
        if shadow:  # a deployable unit
            out.append(f'<rect x="{x+6}" y="{y+6}" width="{w}" height="{h}" rx="{rx}" fill="{c}" opacity=".35"/>')
        out.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" fill="{c}"/>')
        out.append(f'<rect x="{x+2}" y="{y+14}" width="{w-4}" height="{h-16}" rx="{max(rx-4, 0)}" fill="#fff"/>')
        lines = 19 + 17 * len(sub)
        top = y + 14 + (h - 14 - lines) / 2 + 15
        self.text(x + w / 2, top, title, 18, True)
        for i, s in enumerate(sub):
            self.text(x + w / 2, top + 19 + 17 * i, s)

    def cylinder(self, x, y, w, h, title, sub=(), kind="data"):
        c = COLOR[kind]
        self.front.append(f'<path d="M{x} {y+14}v{h-28}c0 19 {w} 19 {w} 0v-{h-28}" fill="#fff" stroke="{c}" stroke-width="3"/>')
        self.front.append(f'<ellipse cx="{x+w/2}" cy="{y+14}" rx="{w/2}" ry="14" fill="{c}"/>')
        self.text(x + w / 2, y + 52, title, 18, True)
        for i, s in enumerate(sub):
            self.text(x + w / 2, y + 71 + 17 * i, s)

    def group(self, x, y, w, h, label):
        self.back.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="none" stroke="{GREY}" stroke-width="2"/>')
        self.text(x + 12, y + 22, label, 14, True, "start", into=self.back)

    def line(self, points, label=None, at=None, dashed=False, arrow=True, color=INK, anchor="middle"):
        d = "M" + " L".join(f"{x:g} {y:g}" for x, y in points)
        extra = (' stroke-dasharray="8 6"' if dashed else "") + (' marker-end="url(#a)"' if arrow else "")
        self.lines.append(f'<path d="{d}" fill="none" stroke="{color}" stroke-width="2.5"{extra}/>')
        if label:
            if at is None:  # the middle of the longest run
                a, b = max(zip(points, points[1:]), key=lambda s: abs(s[0][0] - s[1][0]) + abs(s[0][1] - s[1][1]))
                at = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2 - 7)
            for i, s in enumerate(label.split("\n")):
                x, y, wide = at[0], at[1] + 16 * i, 6.6 * len(s) + 8
                left = {"middle": x - wide / 2, "start": x - 4, "end": x - wide + 4}[anchor]
                self.labels.append(f'<rect x="{left:g}" y="{y-12:g}" width="{wide:g}" height="16" fill="{BG}"/>')
                self.text(x, y, s, anchor=anchor, into=self.labels)

    def legend(self, note, solid="Call", dashed=None):
        y, x = self.h - 28, 40
        if solid:
            self.front.append(f'<path d="M{x} {y}h44" stroke="{INK}" stroke-width="2.5"/>')
            self.text(x + 52, y + 5, solid, anchor="start")
            x += 70 + 7 * len(solid)
        if dashed:
            self.front.append(f'<path d="M{x} {y}h44" stroke="{INK}" stroke-width="2.5" stroke-dasharray="8 6"/>')
            self.text(x + 52, y + 5, dashed, anchor="start")
            x += 70 + 7 * len(dashed)
        self.text(x, y + 5, note, anchor="start")

    def save(self, tradeoff):
        svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {self.w} {self.h}" width="{self.w}" height="{self.h}" '
               f'font-family="Arial, sans-serif" fill="{INK}" text-anchor="middle">\n'
               f'<defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto">'
               f'<path d="M0 0L10 5L0 10z" fill="{INK}"/></marker></defs>\n'
               f'<rect width="{self.w}" height="{self.h}" fill="{BG}"/>\n'
               f'<text x="40" y="46" text-anchor="start" font-size="26" font-weight="bold">{escape(self.title)}</text>\n'
               + "\n".join(self.back + self.lines + self.labels + self.front) + "\n</svg>\n")
        (OUT / f"{self.name}.svg").write_text(svg)
        PAGE.append((self.name, self.title, tradeoff))


# ---------------------------------------------------------------- structure

def context():
    d = Diagram("01-context", "Context: who uses voxel-engine", 900, 560)
    d.box(40, 100, 200, 90, "Player", ["Clicks and keys"], "client")
    d.box(40, 330, 200, 90, "Game developer", ["Writes a game"], "client")
    d.box(350, 100, 200, 90, "Woodcut", ["The test game"], "service", True)
    d.box(350, 330, 200, 90, "voxel-engine", ["Physics and drawing"], "focus", True)
    d.box(660, 100, 200, 90, "vexlo", ["Window and input"], "service")
    d.box(660, 330, 200, 90, "GPU driver", ["Optional, via wgpu"], "external")
    d.line([(240, 145), (350, 145)], "plays")
    d.line([(550, 145), (660, 145)], "shows frames")
    d.line([(450, 196), (450, 330)], "simulates, draws", (450, 266))
    d.line([(240, 375), (350, 375)], "builds on")
    d.line([(550, 375), (660, 375)], "renders")
    d.line([(760, 190), (760, 330)], "draws with", (760, 266))
    d.legend("Offset box: built unit. Red: the engine.")
    d.save("The engine draws into pixels and leaves the window to someone else: easy to host anywhere, "
           "at the cost of copying every GPU frame back before it can be shown.")


def containers():
    d = Diagram("02-containers", "Containers: what gets built in voxel/", 900, 720)
    d.group(20, 76, 600, 450, "voxel/ workspace")
    d.box(60, 130, 220, 90, "woodcut", ["Program"], "service", True)
    d.box(360, 130, 220, 90, "Demos", ["11 example programs"], "service", True)
    d.box(60, 290, 220, 90, "voxel-engine", ["Library"], "focus", True)
    d.box(360, 300, 220, 80, "make_media.py", ["Script"], "service")
    d.cylinder(360, 415, 220, 95, "docs/media", ["Clips and pictures"])
    d.box(660, 130, 210, 90, "vexlo", ["Library in lo-suite"], "external")
    d.box(60, 565, 220, 80, "wgpu", ["Feature gpu only"], "external")
    d.line([(120, 226), (120, 290)], "uses", (120, 262))
    d.line([(420, 226), (420, 255), (220, 255), (220, 290)], "uses", (320, 249))
    d.line([(170, 130), (170, 100), (765, 100), (765, 130)], "opens a window", (680, 94))
    d.line([(170, 386), (170, 565)], "renders", (170, 460))
    d.line([(510, 300), (510, 226)], "runs", (510, 268))
    d.line([(470, 380), (470, 415)], "writes", (480, 401), anchor="start")
    d.legend("Offset box: built unit. Cylinder: stored files. Red: focus.", "Uses")
    d.save("One library with no dependencies by default keeps builds quick; the price is that demo code "
           "(soldiers, cannon, horse) lives outside it and a game has to copy what it wants.")


def suite():
    d = Diagram("03-lo-suite", "lo-suite: which folders depend on which", 900, 640)
    d.box(40, 90, 200, 80, "woodcut", ["voxel/woodcut"], "focus", True)
    d.box(350, 90, 200, 80, "loandash", ["Dashboard"], "service", True)
    d.box(660, 90, 200, 80, "vexlo apps", ["vexlo/apps/*"], "service", True)
    d.box(40, 270, 200, 80, "voxel-engine", ["voxel/engine"], "service")
    d.box(350, 270, 200, 80, "vexlo", ["GPU terminal window"], "service")
    d.box(660, 270, 200, 80, "cstlo", ["Game and audio crates"], "service")
    d.box(40, 450, 200, 80, "weblo-js", ["Scripts for weblo"], "service")
    d.box(350, 450, 200, 80, "weblo", ["Web engine"], "service")
    d.box(660, 450, 200, 80, "stolo", ["Key-value store"], "data")
    d.line([(140, 176), (140, 270)])
    d.line([(246, 130), (295, 130), (295, 290), (350, 290)])
    d.line([(450, 176), (450, 270)])
    d.line([(760, 176), (760, 270)])
    d.line([(660, 150), (605, 150), (605, 290), (550, 290)])
    d.line([(690, 176), (690, 220), (630, 220), (630, 385), (140, 385), (140, 450)])
    d.line([(720, 176), (720, 234), (646, 234), (646, 418), (450, 418), (450, 450)])
    d.line([(866, 130), (882, 130), (882, 490), (860, 490)])
    d.line([(246, 490), (350, 490)])
    d.legend("Offset box: programs. Red: the voxel game.", "Depends on")
    d.save("Path dependencies let folders change together without publishing crates, so the folder layout "
           "has to stay as it is. (texlo links to no other folder and is left out.)")


def components():
    d = Diagram("04-components", "Components inside voxel-engine", 900, 660)
    d.box(345, 270, 210, 100, "Physics", ["physics: state and step()", "shaft: axles and gears"], "focus")
    d.box(40, 100, 230, 100, "Core", ["world: voxel cells", "math, matter: materials"], "data")
    d.box(345, 100, 210, 100, "Soft things", ["ground: grass, snow", "water: particles"])
    d.box(630, 100, 230, 100, "Weapons and fire", ["shot: projectiles, blast", "fire, gun"])
    d.box(630, 270, 230, 100, "Weather and steam", ["rain, fog", "steam: boilers"])
    d.box(345, 470, 210, 100, "Rendering", ["render: CPU and camera", "gpu, tether: ropes"])
    d.box(40, 270, 230, 100, "Your game", ["Owns Physics and Ground"], "client")
    d.line([(270, 320), (345, 320)], "step()")
    d.line([(345, 290), (305, 290), (305, 150), (270, 150)], "stores voxels in", (305, 224))
    d.line([(450, 270), (450, 200)], "steps water", (450, 240))
    d.line([(500, 270), (500, 232), (745, 232), (745, 200)], "steps shots, fire", (640, 225))
    d.line([(555, 320), (630, 320)], "steps")
    d.line([(450, 370), (450, 470)], "fills a Scene", (450, 425))
    d.line([(155, 370), (155, 520), (345, 520)], "draws", (235, 513))
    d.legend("Rectangles group modules. Red: the hub.")
    d.save("Every system adds its methods to one Physics type. Systems can affect each other in a line of code, "
           "but none of them can be taken out on its own.")


def data_model():
    d = Diagram("05-data-model", "What a game holds, and what Physics holds", 900, 640)
    d.group(230, 80, 440, 500, "Physics")
    d.box(260, 120, 180, 90, "statics", ["Terrain and walls"], "data")
    d.box(460, 120, 180, 90, "bodies", ["Voxels, pos, rot, vel"], "focus")
    d.box(260, 240, 180, 90, "ropes, joints", ["gears"], "data")
    d.box(460, 240, 180, 90, "materials", ["number to Stuff"], "data")
    d.box(260, 360, 180, 90, "water, shots", ["smoke, chips, fire"], "data")
    d.box(460, 360, 180, 90, "rain, fog", ["boilers, wind"], "data")
    d.box(360, 475, 180, 85, "hits", ["What shots struck"], "data")
    d.box(30, 260, 170, 100, "Your game", ["Rules and input"], "client")
    d.box(700, 140, 170, 100, "Ground", ["Held by the game,", "updated after step"])
    d.box(700, 380, 170, 100, "Scene, Canvas", ["Rebuilt each frame"])
    d.line([(200, 310), (230, 310)])
    d.line([(115, 360), (115, 520), (360, 520)], "reads after each step", (230, 513))
    d.line([(115, 260), (115, 62), (785, 62), (785, 140)])
    d.line([(670, 430), (700, 430)])
    d.text(785, 505, "filled from Physics and Ground")
    d.legend("Red: what moves. Navy: data.", "Owns, reads or fills")
    d.save("Plain public fields make anything reachable and easy to script, but nothing stops a game from "
           "leaving an index pointing at a body it has already emptied.")


# ---------------------------------------------------------------- flows

def snake(d, steps, x0=40, y0=100, w=220, h=90, gapx=80, gapy=70, per=3):
    """Boxes read left to right, then right to left on the next row."""
    spots = []
    for i, (title, sub, kind) in enumerate(steps):
        row, col = divmod(i, per)
        col = per - 1 - col if row % 2 else col
        x, y = x0 + col * (w + gapx), y0 + row * (h + gapy)
        spots.append((x, y, row))
        d.box(x, y, w, h, title, sub, kind)
    for (x, y, r), (nx, ny, nr) in zip(spots, spots[1:]):
        if r != nr:
            d.line([(x + w / 2, y + h), (nx + w / 2, ny)])
        elif nx > x:
            d.line([(x + w, y + h / 2), (nx, ny + h / 2)])
        else:
            d.line([(x, y + h / 2), (nx + w, ny + h / 2)])


def frame():
    d = Diagram("06-game-loop", "One frame of a game", 900, 590)
    snake(d, [("Input", ["Move hands, pull triggers"], "client"), ("Game rules", ["Cut, ignite, shoot, pour"], "client"),
              ("world.step(dt)", ["All the physics"], "focus"), ("ground.update", ["Tear grass, press snow"], "service"),
              ("Build the Scene", ["Statics, ground, bodies"], "service"), ("Render", ["CPU or GPU"], "service"),
              ("Overlays", ["Ropes, water, fog, effects"], "service"), ("Show", ["Window or file"], "external")])
    d.legend("Red: the engine's step.", "Then")
    d.save("A single fixed order is easy to follow and to repeat, but drawing waits for physics, so a slow "
           "step is a slow frame.")


def step_order():
    d = Diagram("07-step-order", "Inside world.step: the order systems run", 900, 560)
    snake(d, [("Water", ["Particles move, floats"], "service"), ("Rigid bodies", ["Substeps of 1/240 s"], "focus"),
              ("Ropes", ["Break, sag, drape"], "service"), ("Shots", ["Fly and hit"], "service"),
              ("Steam", ["Boilers and jets"], "service"), ("Smoke and fog", ["Drift with the wind"], "service"),
              ("Rain", ["Fall, soak, pool"], "service"), ("Fire", ["Spread and consume"], "service"),
              ("Banks", ["Every 0.2 s: burst?"], "service")])
    d.legend("Red: where most of the time goes with many bodies.", "Then")
    d.save("Running systems one after another avoids solving them together; an effect from a later system "
           "(fire eating a rope) is felt one frame late.")


def substep():
    d = Diagram("08-substep", "One rigid-body substep", 900, 460)
    snake(d, [("Gravity", ["Shafts: only if unbalanced"], "service"), ("Outside forces", ["Wind, water, sails, brakes"], "service"),
              ("Find contacts", ["Sample points in solids"], "service"), ("Solve, 10 passes", ["Contacts, ropes, joints, gears"], "focus"),
              ("Correct overlaps", ["Push out what is left"], "service"), ("Move", ["Position, turn, damp"], "service")],
          w=230, gapx=65)
    d.legend("Red: the solver.", "Then")
    d.save("Point samples and repeated impulses are small and stable enough for a game, but are not exact: "
           "shallow edge overlaps can be missed.")


def draw_order():
    d = Diagram("09-draw-order", "Drawing: what goes over what", 900, 590)
    snake(d, [("Scene", ["draw_statics, ground, bodies"], "service"), ("Render", ["scene.draw or GpuRenderer"], "focus"),
              ("Ropes", ["draw_ropes"], "service"), ("Water", ["water.draw"], "service"),
              ("Fog", ["draw_fog"], "service"), ("Effects", ["Shots, flames, smoke, rain"], "service"),
              ("Flying clumps", ["draw_debris"], "service"), ("Canvas", ["Pixels, depth, picks"], "data")])
    d.legend("Red: where the picture is made.", "Drawn next")
    d.save("Layering effects over a finished picture works with either renderer, but fog cannot stop at walls "
           "and clumps draw over everything.")


def click():
    d = Diagram("10-click-to-chop", "Sequence: a click chops the tree in Woodcut", 900, 600)
    heads = [("Player", "client"), ("vexlo", "external"), ("App", "service"), ("Canvas", "data"), ("Yard rules", "focus")]
    xs = [100, 275, 450, 625, 800]
    for x, (name, kind) in zip(xs, heads):
        d.box(x - 70, 80, 140, 60, name, (), kind)
        d.back.append(f'<path d="M{x} 140V540" stroke="{GREY}" stroke-width="2" fill="none"/>')
    p, v, a, c, y = xs
    d.line([(p, 185), (v, 185)], "click", dashed=True)
    d.line([(v, 225), (a, 225)], "event(Press)", dashed=True)
    d.line([(a, 265), (c, 265)], "pick_at(x, y)")
    d.line([(c, 305), (a, 305)], "body and voxel")
    d.line([(a, 345), (y, 345)], "chop(body, voxel)", (712, 338))
    d.line([(a, 400), (y, 400)], "tick() 30 times a second", (625, 393))
    d.line([(a, 445), (c, 445)], "draw the Scene")
    d.line([(a, 485), (v, 485)], "stream pixels")
    d.line([(v, 525), (p, 525)], "new frame", dashed=True)
    d.legend("Time runs downward.", "Call or return", "Event or display")
    d.save("Looking the voxel up in the last picture is exact for what the player sees and needs no ray casting, "
           "but it only ever answers about what was drawn.")


def interactions():
    d = Diagram("11-interactions", "What affects what", 900, 640)
    cols = ["Bodies", "Ropes", "Water", "Fire", "Smoke", "Fog", "Ground"]
    rows = [("Wind", ["push", "sway", "waves", "spreads", "carries", "thins", "spreads fire"]),
            ("Water", ["floats", "bears up", "", "puts out", "", "thickens", "wets, melts"]),
            ("Rain", ["", "", "pools", "puts out", "thins", "", "soaks"]),
            ("Fire", ["consumes", "burns through", "", "spreads", "", "clears", "lights grass"]),
            ("Steam", ["jet pushes", "", "", "", "adds puffs", "", ""]),
            ("Bodies", ["collide", "hang from", "stir", "fuel", "", "", "tear, press"])]
    x0, y0, cw, ch = 150, 130, 102, 62
    for i, name in enumerate(cols):
        d.text(x0 + cw * i + cw / 2, y0 - 14, name, 15, True)
    d.text(x0 + cw * 3.5, 82, "acts on", 14)
    d.text(40, y0 - 14, "This", 15, True, "start")
    for r, (name, cells) in enumerate(rows):
        y = y0 + ch * r
        d.text(40, y + ch / 2 + 5, name, 16, True, "start")
        for i, s in enumerate(cells):
            x = x0 + cw * i
            fill = COLOR["service"] if s else "none"
            d.front.append(f'<rect x="{x+3}" y="{y+3}" width="{cw-6}" height="{ch-6}" fill="{fill}" opacity=".28"/>')
            d.front.append(f'<rect x="{x+3}" y="{y+3}" width="{cw-6}" height="{ch-6}" fill="none" stroke="{GREY}"/>')
            if s:
                d.text(x + cw / 2, y + ch / 2 + 5, s)
    d.legend("Filled, with a word: the row acts on the column. Empty: no effect.", None)
    d.save("A table shows 28 links that arrows could not without crossing. Each is a simple game rule, "
           "not a coupled simulation.")


def power():
    d = Diagram("12-power", "Turning power: wind, water and steam", 900, 560)
    d.box(40, 90, 200, 80, "Wind", ["world.wind"], "external")
    d.box(40, 230, 200, 80, "Falling water", ["Drops hit paddles"], "external")
    d.box(40, 370, 200, 80, "Steam jet", ["From a boiler"], "external")
    d.box(350, 230, 200, 80, "Shaft", ["mount(body, ...)"], "focus")
    d.box(660, 230, 200, 80, "Driven shaft", ["world.gear(a, b, r)"], "service")
    d.box(660, 370, 200, 80, "Millstone", ["Drag or brake loads it"], "service")
    d.line([(240, 130), (450, 130), (450, 230)], "pushes sail vanes", (345, 123))
    d.line([(240, 270), (350, 270)], "pushes")
    d.line([(240, 410), (450, 410), (450, 310)], "pushes paddles", (345, 403))
    d.line([(550, 270), (660, 270)], "gear ratio")
    d.line([(760, 310), (760, 370)], "turns")
    d.legend("Red: any body mounted on an axle.", "Drives")
    d.save("A gear is just a speed ratio between two shafts: cheap and it never jitters, but it cannot slip "
           "or break.")


def shot_life():
    d = Diagram("13-shot-life", "The life of a shot", 900, 600)
    d.box(40, 100, 200, 80, "Fired", ["shoot, grapeshot"], "client", round_=True)
    d.box(350, 100, 200, 80, "Flying", ["Gravity, drag, wind"], "service", round_=True)
    d.box(350, 260, 200, 80, "Hit", ["Energy against toughness"], "focus", round_=True)
    d.box(40, 260, 200, 80, "Breaks through", ["Loses the energy spent"], "service", round_=True)
    d.box(40, 430, 200, 80, "Sticks", ["Arrow"], "service", round_=True)
    d.box(260, 430, 180, 80, "Spent", ["Bullet"], "service", round_=True)
    d.box(460, 430, 180, 80, "Explodes", ["Shell: blast"], "service", round_=True)
    d.box(660, 430, 200, 80, "Bounces, rolls", ["Ball and grape"], "service", round_=True)
    d.line([(240, 140), (350, 140)])
    d.line([(450, 180), (450, 260)], "meets a solid", (450, 224))
    d.line([(350, 300), (240, 300)], "strong enough")
    d.line([(140, 260), (140, 220), (390, 220), (390, 180)], "flies on", (262, 213))
    d.line([(450, 340), (450, 390), (140, 390), (140, 430)], "if not", (250, 383))
    d.line([(450, 390), (350, 390), (350, 430)])
    d.line([(450, 390), (550, 390), (550, 430)])
    d.line([(450, 390), (760, 390), (760, 430)])
    d.line([(860, 470), (880, 470), (880, 140), (550, 140)], "until it stops", (780, 133))
    d.legend("Rounded: a state. Red: where it is decided.", "Becomes")
    d.save("Shots are points or balls moved in short hops, so fast ones never tunnel, but they pass through "
           "each other.")


# ---------------------------------------------------------------- states

def boiler():
    d = Diagram("14-boiler", "States of a boiler", 900, 520)
    d.box(40, 120, 200, 90, "Cold", ["No fire under it"], "data", round_=True)
    d.box(350, 120, 200, 90, "Heating", ["Water warms"], "service", round_=True)
    d.box(660, 120, 200, 90, "Boiling", ["Pressure builds"], "service", round_=True)
    d.box(660, 340, 200, 90, "Venting", ["Valve blowing"], "service", round_=True)
    d.box(350, 340, 200, 90, "Burst", ["Shell split, blast"], "focus", round_=True)
    d.line([(240, 145), (350, 145)], "flames near")
    d.line([(350, 190), (240, 190)], "fire out", (295, 208))
    d.line([(550, 165), (660, 165)], "100 °C")
    d.line([(720, 210), (720, 340)], "above valve (6)", (720, 280))
    d.line([(800, 340), (800, 210)], "85% of it", (812, 310), anchor="start")
    d.line([(660, 190), (600, 190), (600, 385), (550, 385)], "above\nstrength (10)", (600, 270))
    d.text(450, 470, "The throttle can be opened in any state with pressure: the jet then drains it.")
    d.legend("Rounded: a state. Red: the end.", "Changes to")
    d.save("Heat comes from voxels that are really burning, so fire, water and fuel all matter; pressure "
           "itself is one number, not simulated gas.")


def flintlock():
    d = Diagram("15-flintlock", "States of a flintlock", 900, 500)
    d.box(40, 140, 220, 90, "Ready", ["Loaded and primed"], "service", round_=True)
    d.box(340, 140, 220, 90, "Sparked", ["0.1 s delay"], "focus", round_=True)
    d.box(640, 140, 220, 90, "Loading", ["reload seconds"], "service", round_=True)
    d.line([(260, 185), (340, 185)], "pull()")
    d.line([(560, 185), (640, 185)], "bang")
    d.line([(750, 230), (750, 310), (150, 310), (150, 230)], "loaded", (450, 303))
    d.line([(150, 140), (150, 95), (750, 95), (750, 140)], "misfire: 40% of reload", (450, 88))
    d.text(450, 370, "bang = update(dt) returns true: fire the musket_ball then.")
    d.text(450, 395, "Misfire chance: 4% in still dry air, up with wind, and with rain on an uncovered lock.")
    d.legend("Rounded: a state. Red: the spark.", "Changes to")
    d.save("The lock only keeps time and luck. The ball, smoke and recoil are the game's to fire, which keeps "
           "it usable for any gun.")


def burning():
    d = Diagram("16-burning-voxel", "States of a voxel that can burn", 900, 540)
    d.box(40, 130, 200, 90, "Cold", ["Not tracked"], "data", round_=True)
    d.box(350, 130, 200, 90, "Warming", ["heat below 1"], "service", round_=True)
    d.box(660, 130, 200, 90, "Alight", ["Heats neighbours"], "focus", round_=True)
    d.box(350, 350, 200, 90, "Wet", ["Will not light, 3 s"], "service", round_=True)
    d.box(660, 350, 200, 90, "Gone", ["Voxel removed"], "data", round_=True)
    d.line([(240, 155), (350, 155)], "near a flame")
    d.line([(350, 195), (240, 195)], "cools", (295, 213))
    d.line([(550, 175), (660, 175)], "heat 1")
    d.line([(760, 220), (760, 350)], "burnt out", (760, 290))
    d.line([(690, 220), (690, 300), (500, 300), (500, 350)], "water or rain", (595, 293))
    d.line([(350, 395), (140, 395), (140, 220)], "dries", (245, 388))
    d.line([(140, 130), (140, 92), (760, 92), (760, 130)], "ignite() or burning arrow", (450, 85))
    d.legend("Rounded: a state. Red: flames.", "Changes to")
    d.save("Only voxels near fire are tracked, so an unburnt world costs nothing; air, oxygen and real heat "
           "are not modelled.")


def rope_states():
    d = Diagram("17-rope", "States of a rope or chain", 900, 440)
    d.box(40, 140, 220, 90, "Slack", ["Sags and drapes"], "service", round_=True)
    d.box(340, 140, 220, 90, "Taut", ["Pulls, never pushes"], "focus", round_=True)
    d.box(640, 140, 220, 90, "Broken", ["Falls in two"], "data", round_=True)
    d.line([(260, 160), (340, 160)], "stretched")
    d.line([(340, 210), (260, 210)], "eased", (300, 228))
    d.line([(560, 185), (640, 185)], "too much")
    d.line([(150, 230), (150, 300), (750, 300), (750, 230)], "burnt through", (450, 293))
    d.text(450, 355, "Breaks when the smoothed load passes strength: rope 30,000, chain 250,000.")
    d.legend("Rounded: a state. Red: under load.", "Changes to")
    d.save("A rope pulls straight between its two ends, which is cheap and stable, so it cannot wrap round a "
           "post and pull from there.")


def ground_states():
    d = Diagram("18-ground", "States of a patch of ground", 900, 540)
    d.box(350, 210, 200, 90, "Grass", ["May be wet"], "focus", round_=True)
    d.box(660, 210, 200, 90, "Bare earth", ["Darker with wear"], "service", round_=True)
    d.box(350, 390, 200, 90, "Burning", ["Spreads downwind"], "service", round_=True)
    d.box(660, 390, 200, 90, "Burnt", ["Black"], "data", round_=True)
    d.box(40, 210, 200, 90, "Snow", ["Lying on grass"], "data", round_=True)
    d.box(40, 70, 200, 80, "Trench", ["Pressed, with ridges"], "service", round_=True)
    d.line([(550, 255), (660, 255)], "dragged over")
    d.line([(450, 300), (450, 390)], "flame near", (450, 350))
    d.line([(550, 435), (660, 435)], "burns out")
    d.line([(350, 435), (300, 435), (300, 280), (350, 280)], "water", (300, 362))
    d.line([(240, 255), (350, 255)], "melts")
    d.line([(140, 210), (140, 150)], "something heavy", (152, 186), anchor="start")
    d.legend("Rounded: a state. Red: the usual start.", "Changes to")
    d.save("Ground is a height-free layer of columns: it can be torn, soaked and burnt, but a trench does not "
           "change collision.")


def build_pipeline():
    d = Diagram("19-build-and-docs", "How the engine is tested and its pictures made", 900, 660)
    d.box(40, 100, 220, 90, "GUIDE.md", ["Rust code blocks"], "client")
    d.box(340, 100, 220, 90, "cargo test", ["Unit tests and doctests"], "focus")
    d.box(640, 100, 220, 90, "engine/src", ["Code under test"], "data")
    d.box(40, 320, 220, 90, "make_media.py", ["Runs each demo"], "service")
    d.box(340, 320, 220, 90, "Demos", ["Write .ppm frames"], "service", True)
    d.box(640, 320, 220, 90, "ffmpeg", ["Frames to WebP"], "external")
    d.cylinder(640, 480, 220, 100, "docs/media", ["Clips in the README"])
    d.line([(340, 145), (260, 145)], "compiles")
    d.line([(560, 145), (640, 145)], "checks")
    d.line([(260, 365), (340, 365)], "cargo run")
    d.line([(566, 365), (640, 365)], "frames")
    d.line([(450, 320), (450, 250), (750, 250), (750, 190)], "use", (600, 243))
    d.line([(750, 410), (750, 480)], "writes", (762, 450), anchor="start")
    d.legend("Red: the check before any change. Cylinder: stored files.", "Calls or feeds")
    d.save("The clips are rebuilt from the real demos, so they cannot drift from the code, but someone has to "
           "run the script and look at them.")


def main():
    OUT.mkdir(exist_ok=True)
    for draw in (context, containers, suite, components, data_model, frame, step_order, substep, draw_order, click,
                 interactions, power, shot_life, boiler, flintlock, burning, rope_states, ground_states, build_pipeline):
        draw()
    groups = {1: "Structure", 6: "How it runs", 14: "States", 19: "Tooling"}
    out = ["# Diagrams", "", "Drawn for voxel-engine 0.2.0. Rebuild with `python3 docs/make_diagrams.py`.", ""]
    for n, (name, title, tradeoff) in enumerate(PAGE, 1):
        if n in groups:
            out += [f"## {groups[n]}", ""]
        out += [f"### {title}", "", f"![{title}](diagrams/{name}.svg)", "", f"**Trade-off:** {tradeoff}", ""]
    (DOCS / "DIAGRAMS.md").write_text("\n".join(out))
    print(len(PAGE), "diagrams")


if __name__ == "__main__":
    main()
