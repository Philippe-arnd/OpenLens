#!/usr/bin/env python3
"""Build the product page (site/) into _site/ for GitHub Pages.

Usage: build.py <tag> <date> <release-url> [notes.md]
The notes are docs/releases/<tag>.md when present: its first paragraph is the
summary and the top-level bullets of "Highlights" become the list. They may
also be the body of the release: text, never HTML.
"""
import html, os, re, shutil, sys

from stamp import stamp

tag, date, url = sys.argv[1:4]
notes_path = sys.argv[4] if len(sys.argv) > 4 else f"docs/releases/{tag}.md"

def inline(s):
    """Markdown of one paragraph or bullet as HTML. Only text and http(s)
    links come out: everything is escaped first, quotes too, since a link's
    address goes into an attribute."""
    s = html.escape(s, quote=True)
    s = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", s, flags=re.S)
    s = re.sub(r"`([^`]+)`", r"<code>\1</code>", s)
    s = re.sub(r"\[([^\]]+)\]\((https?://[^)\s<>]+)\)", r'<a href="\2">\1</a>', s)
    s = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", s)  # any other link: keep its text
    return s

def bullets(text):
    """The top-level bullets of a list, each with the lines it wraps on. The
    bullets under one are left out."""
    items, on = [], False
    for line in text.splitlines():
        if line.startswith("- "):
            items.append(line[2:].strip())
            on = True
        elif not line.strip() or re.match(r"\s*[-*+] ", line):
            on = False
        elif on:
            items[-1] += " " + line.strip()
    return items

summary, items = "", []
if os.path.exists(notes_path):
    text = open(notes_path, encoding="utf-8").read()
    # Notes that open with a section (a patch release: its entries) have none.
    intro = re.split(r"^##", text, maxsplit=1, flags=re.M)[0]
    paras = [p.strip() for p in re.split(r"\n\s*\n", intro) if p.strip() and not p.lstrip().startswith("#")]
    summary = paras[0] if paras else "What changed is in the release notes."
    m = re.search(r"^## .*Highlights.*?\n(.*?)(?=^## |\Z)", text, re.S | re.M)
    if m:
        items = bullets(m.group(1))
highlights = "<ul>" + "".join(f"<li>{inline(i)}</li>" for i in items) + "</ul>" if items else ""
minor = ".".join(tag.lstrip("v").split(".")[:2])

out = "_site"
shutil.rmtree(out, ignore_errors=True)
shutil.copytree("site", out)
os.makedirs(f"{out}/img", exist_ok=True)
page = open(f"{out}/index.html", encoding="utf-8").read()
# Every image the page names is copied, and a missing one fails the build.
# PNGs are stamped with their hash (#439), so a new screenshot gets a new URL.
for f in sorted(set(re.findall(r"img/([A-Za-z0-9_.-]+\.(?:png|svg))", page))):
    if not os.path.isfile(f"docs/img/{f}"):
        sys.exit(f"index.html names img/{f}, which is not in docs/img")
    shutil.copy(f"docs/img/{f}", f"{out}/img/{f}")
page, missing = stamp(page, "img/")
if missing:
    sys.exit("index.html names missing images: " + ", ".join(missing))
values = {"VERSION": html.escape(tag), "DATE": html.escape(date), "RELEASE_URL": html.escape(url),
          "CHANNEL": html.escape(minor), "SUMMARY": inline(summary), "HIGHLIGHTS": highlights}

def fill(m):
    if m[1] not in values:
        sys.exit("unknown placeholder in index.html: " + m[0])
    return values[m[1]]

# In one pass: braces in the notes are text, not a placeholder.
page = re.sub(r"\{\{(.*?)\}\}", fill, page)
open(f"{out}/index.html", "w", encoding="utf-8").write(page)
open(f"{out}/.nojekyll", "w").close()
print(f"built {out}/ for {tag}: {len(items)} highlights")
