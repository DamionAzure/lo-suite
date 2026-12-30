#!/usr/bin/env python3
"""Draws every reference diagram in docs/reference from docs/specs, and writes the pages that show them.

    python3 docs/make_diagrams.py              # everything, from the repo root
    python3 docs/make_diagrams.py cstlo.py     # only these spec files; no index, no coverage report

It stops with a list of problems if a diagram overlaps itself, names a file or identifier that is not in
the code, or (on a full run) if a source file appears in no diagram.
"""
import shutil
import sys
from pathlib import Path

DOCS = Path(__file__).resolve().parent
sys.path.insert(0, str(DOCS))
sys.dont_write_bytecode = True
import diagramlib  # noqa: E402

# The order of the index. Folders not named here follow, alphabetically.
ORDER = ["suite", "vexlo", "cstlo", "weblo", "stolo", "texlo", "loandash", "link"]
# These have their own diagrams and generator.
ELSEWHERE = ("voxel/",)


def rank(key):
    folder = diagramlib.PARTS[key]["dir"]
    top = "suite" if folder in (".", "") else folder.split("/")[0]
    return (ORDER.index(top) if top in ORDER else len(ORDER), folder, key)


def main():
    chosen = sys.argv[1:]
    specs = [DOCS / "specs" / c for c in chosen] if chosen else sorted((DOCS / "specs").glob("*.py"))
    if not chosen:
        shutil.rmtree(DOCS / "reference", ignore_errors=True)
    names = {k: getattr(diagramlib, k) for k in ("part", "graph", "flow", "modules", "sequence", "table", "N", "E", "G")}
    for spec in specs:
        exec(compile(spec.read_text(), str(spec), "exec"), dict(names))

    total = sum(len(p["pages"]) for p in diagramlib.PARTS.values())
    if not chosen:
        covered = set().union(*(p["covered"] for p in diagramlib.PARTS.values()))
        for f in diagramlib.sources("."):
            if f not in covered and not f.startswith(ELSEWHERE) and not f.startswith("docs/"):
                diagramlib.PROBLEMS.append(("coverage", f"{f} is in no diagram"))
        write_pages(total)
    for where, what in diagramlib.PROBLEMS:
        print(f"PROBLEM {where}: {what}")
    print(f"{total} diagrams, {len(diagramlib.PARTS)} parts, {len(diagramlib.PROBLEMS)} problems")
    sys.exit(1 if diagramlib.PROBLEMS else 0)


def write_pages(total):
    keys = sorted(diagramlib.PARTS, key=rank)
    index = ["# lo-suite diagrams", "",
             f"{total} diagrams, one page for each part: the detailed reference behind the short ones in the READMEs. "
             "Redraw them with `python3 docs/make_diagrams.py`.", "",
             "| Part | Folder | Diagrams |", "|---|---|---|"]
    for key in keys:
        p = diagramlib.PARTS[key]
        folder = "(whole repo)" if p["dir"] == "." else f"`{p['dir']}`"
        index.append(f"| [{p['title']}](parts/{key}.md) | {folder} | {len(p['pages'])} |")
        page = [f"# {p['title']}", "", "[All parts](../DIAGRAMS.md)", ""]
        if p["about"]:
            page += [p["about"], ""]
        for name, title, tradeoff in p["pages"]:
            page += [f"## {title}", "", f"![{title}](../reference/{key}/{name}.svg)", "", f"**Trade-off:** {tradeoff}", ""]
        (DOCS / "parts").mkdir(exist_ok=True)
        (DOCS / "parts" / f"{key}.md").write_text("\n".join(page))
    index += ["", "`voxel/` has its own set: [voxel diagrams](../voxel/docs/DIAGRAMS.md).", ""]
    (DOCS / "DIAGRAMS.md").write_text("\n".join(index))


if __name__ == "__main__":
    main()
