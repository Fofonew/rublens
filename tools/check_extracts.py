"""Tells what changed in the sources of crates/ts-map/data/extracts.json.

Compares the extracts of tarkov.dev (names, sides, prices, for each game mode)
and the extraction tables of the wiki with the last state that was reviewed.
Nothing is corrected here: a wiki can be wrong, someone has to read it.

    python tools/check_extracts.py [report.md]   what changed; no report if nothing did
    python tools/check_extracts.py --reviewed    keeps the current state as the reviewed one

Only the fingerprint of the wiki rows is kept, not their text.
"""

import hashlib
import json
import re
import sys
import urllib.parse
import urllib.request
from pathlib import Path

DATA = Path(__file__).resolve().parent.parent / "crates/ts-map/data"
TABLE = DATA / "extracts.json"
REVIEWED = Path(__file__).resolve().parent / "extracts-reviewed.json"
MODES = ["regular", "pve", "pvp-season"]
WIKI = "https://escapefromtarkov.fandom.com"
PAGES = [
    "Customs", "Factory", "Ground Zero", "Icebreaker", "Interchange", "Lighthouse", "Reserve", "Shoreline",
    "Streets of Tarkov", "The Lab", "The Labyrinth", "Woods",
]  # fmt: skip
# Maps that share the entries of another one in the table.
VARIANTS = {"night-factory": "factory", "ground-zero-21": "ground-zero", "the-lab-dark": "the-lab"}


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "extract-check/1.0"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def extracts_of_tarkov_dev():
    found = {}
    for mode in MODES:
        for m in get(f"https://json.tarkov.dev/{mode}/maps")["data"]["maps"].values():
            for e in m.get("extracts") or []:
                item = e.get("transferItem")
                price = f"{item['count']} x {item['item']}" if item else "-"
                key = f"{m['normalizedName']} / {e['name']} ({e.get('faction') or 'any'})"
                found.setdefault(key, {})[mode] = price
    return found


def rows_of_the_wiki(text):
    """Name of each row of the extraction table, with the fingerprint of the row."""
    start = re.search(r"==+ *Extractions? *==+", text)
    if not start:
        return {}
    table = text[start.end() :].split("\n|}", 1)[0]
    rows = {}
    for row in table.split("\n|-")[1:]:
        cells = [c.strip() for c in re.split(r"\n[|!]", row)]
        name = next((c.lstrip("| ") for c in cells if c and not c.lstrip("!| ").startswith("[[File:")), "?")
        name = re.sub(r"<.*", "", name.split("\n")[0].rsplit("|", 1)[-1]).strip() or "?"
        while name in rows:
            name += "'"
        rows[name] = hashlib.sha256(re.sub(r"\s+", " ", row).encode()).hexdigest()[:12]
    return rows


def current():
    wiki = {}
    for page in PAGES:
        query = {"action": "parse", "page": page, "prop": "wikitext", "format": "json", "formatversion": 2, "redirects": 1}
        rows = rows_of_the_wiki(get(f"{WIKI}/api.php?{urllib.parse.urlencode(query)}")["parse"]["wikitext"])
        if not rows:
            raise SystemExit(f"no extraction table read on the page {page}: its layout changed")
        wiki[page] = rows
    return {"tarkov_dev": extracts_of_tarkov_dev(), "wiki": wiki}


def quoted(name):
    """Anyone can edit the wiki: a name must not become a mention, a link or an image in the issue."""
    return "`" + re.sub(r"[`\s]+", " ", str(name)).strip()[:120] + "`"


def compare(before, now, describe):
    lines = [f"- new: {quoted(k)} {describe(now[k])}" for k in now.keys() - before.keys()]
    lines += [f"- gone: {quoted(k)}" for k in before.keys() - now.keys()]
    lines += [f"- changed: {quoted(k)} {describe(now[k])}" for k in now.keys() & before.keys() if now[k] != before[k]]
    return sorted(lines)


def report(before, now, table):
    out = []
    lines = compare(before["tarkov_dev"], now["tarkov_dev"], lambda p: quoted(", ".join(f"{m}: {v}" for m, v in p.items())))
    if lines:
        out += ["## tarkov.dev", *lines, ""]
    for page, rows in now["wiki"].items():
        lines = compare(before["wiki"].get(page, {}), rows, lambda _: "")
        if lines:
            out += [f"## [{page}]({WIKI}/wiki/{page.replace(' ', '_')}#Extractions)", *lines, ""]
    known = set()
    for key in now["tarkov_dev"]:
        name, extract = key.rsplit(" (", 1)[0].split(" / ", 1)
        known.add((VARIANTS.get(name, name), extract))
    lost = sorted(f"- {quoted(f'{m} / {e}')}" for m, rules in table["maps"].items() for e in rules if (m, e) not in known)
    if lost:
        out += ["## Entries of extracts.json without an extract", *lost, ""]
    if out:
        out += [
            "Correct `crates/ts-map/data/extracts.json` and its `updated` date if needed, then run "
            "`python tools/check_extracts.py --reviewed` and commit both files.",
        ]
    return "\n".join(out)


def main():
    now = current()
    if "--reviewed" in sys.argv:
        REVIEWED.write_text(json.dumps(now, indent=1, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
        print(f"kept: {len(now['tarkov_dev'])} extracts, {sum(map(len, now['wiki'].values()))} rows of the wiki")
        return
    before = json.loads(REVIEWED.read_text(encoding="utf-8"))
    text = report(before, now, json.loads(TABLE.read_text(encoding="utf-8")))
    print(text or "nothing changed")
    if text and len(sys.argv) > 1:
        Path(sys.argv[1]).write_text(text + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
