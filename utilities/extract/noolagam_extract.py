"""Noolagam extract utility: covers, PDF metadata and PDF text checks.

The app runs this after a scan with a job file listing books that still need
work, then reads one JSON object per line from stdout. It never writes anything
next to the book files: covers go into the covers folder, named by fingerprint.

Job (JSON list):
  [{"fileId": 12, "fingerprint": "9f2c41d07a1be3c8", "path": "E:\\Books\\x.pdf", "format": "pdf"}]

Output (JSON lines):
  {"event": "item", "fileId": 12, "cover": "9f2c41d07a1be3c8.jpg",
   "pdf": {"title": "...", "author": "...", "pages": 320, "text": "tamil" | "other" | "none"}}
  {"event": "item", "fileId": 13, "cover": null, "error": "reason"}
  {"event": "finished", "covers": 1, "noCover": 0, "failed": 1}

Cover sources, best first:
  EPUB  cover image named in the OPF, else an image named cover, else the largest image
  PDF   first page rendered (PyMuPDF)
  CBZ   first image in natural order; CBR the same (needs rarfile + unrar on PATH)
  AZW3  the cover record named in the EXTH header
  Audio the embedded picture (mutagen)
"""

from __future__ import annotations

import argparse
import io
import json
import os
import re
import struct
import sys
import zipfile
from pathlib import Path, PurePosixPath
from xml.etree import ElementTree as ET

from PIL import Image

TARGET_HEIGHT = 300
MAX_BYTES = 40 * 1024
IMAGE_EXT = (".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp")
TEXT_SAMPLE_PAGES = 6


def emit(**obj) -> None:
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def natural_key(s: str):
    return [int(t) if t.isdigit() else t.lower() for t in re.split(r"(\d+)", s)]


def low_priority() -> None:
    """Run in the background at low priority, as the spec asks."""
    if os.name == "nt":
        import ctypes

        BELOW_NORMAL_PRIORITY_CLASS = 0x00004000
        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS)
    else:
        try:
            os.nice(10)
        except OSError:
            pass


# ---------- cover sources ----------

def epub_cover(path: Path) -> bytes | None:
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        try:
            container = ET.fromstring(z.read("META-INF/container.xml"))
            rootfile = container.find(".//{*}rootfile").get("full-path")
            opf = ET.fromstring(z.read(rootfile))
            base = PurePosixPath(rootfile).parent
            manifest = {i.get("id"): i for i in opf.iter() if i.tag.endswith("item")}
            href = None
            for item in manifest.values():  # EPUB 3
                if "cover-image" in (item.get("properties") or ""):
                    href = item.get("href")
                    break
            if href is None:  # EPUB 2
                for meta in opf.iter():
                    if meta.tag.endswith("meta") and meta.get("name") == "cover":
                        item = manifest.get(meta.get("content"))
                        if item is not None:
                            href = item.get("href")
                        break
            if href:
                target = str(base / href) if str(base) != "." else href
                if target in names:
                    return z.read(target)
        except (KeyError, ET.ParseError, AttributeError):
            pass
        images = [n for n in names if n.lower().endswith(IMAGE_EXT)]
        named = [n for n in images if "cover" in n.lower()]
        if named:
            return z.read(named[0])
        if images:
            return z.read(max(images, key=lambda n: z.getinfo(n).file_size))
    return None


def cbz_cover(path: Path) -> bytes | None:
    with zipfile.ZipFile(path) as z:
        images = sorted((n for n in z.namelist() if n.lower().endswith(IMAGE_EXT)), key=natural_key)
        return z.read(images[0]) if images else None


def cbr_cover(path: Path) -> bytes | None:
    import rarfile

    with rarfile.RarFile(path) as r:
        images = sorted((n for n in r.namelist() if n.lower().endswith(IMAGE_EXT)), key=natural_key)
        return r.read(images[0]) if images else None


def azw3_cover(path: Path) -> bytes | None:
    data = path.read_bytes()
    if data[60:68] != b"BOOKMOBI":
        return None
    count = struct.unpack(">H", data[76:78])[0]
    offsets = [struct.unpack(">I", data[78 + i * 8: 82 + i * 8])[0] for i in range(count)] + [len(data)]
    r0 = data[offsets[0]:offsets[1]]
    if r0[16:20] != b"MOBI":
        return None
    mobi_len = struct.unpack(">I", r0[20:24])[0]
    first_image = struct.unpack(">I", r0[108:112])[0]
    exth = 16 + mobi_len
    cover_off = None
    if r0[exth:exth + 4] == b"EXTH":
        n = struct.unpack(">I", r0[exth + 8:exth + 12])[0]
        at = exth + 12
        for _ in range(n):
            typ, ln = struct.unpack(">II", r0[at:at + 8])
            if typ == 201:
                cover_off = struct.unpack(">I", r0[at + 8:at + 12])[0]
            at += ln
    if cover_off is None or first_image + cover_off >= count:
        return None
    i = first_image + cover_off
    return data[offsets[i]:offsets[i + 1]]


def audio_cover(path: Path) -> bytes | None:
    import mutagen

    f = mutagen.File(path)
    if f is None or f.tags is None:
        return None
    tags = f.tags
    if hasattr(tags, "getall"):  # ID3 (mp3)
        pics = tags.getall("APIC")
        return pics[0].data if pics else None
    covr = tags.get("covr")  # MP4 (m4a, m4b)
    return bytes(covr[0]) if covr else None


def pdf_work(path: Path) -> tuple[Image.Image | None, dict]:
    """Cover from page 1, plus title, author, pages and what kind of text it has."""
    import pymupdf

    with pymupdf.open(path) as doc:
        if doc.needs_pass:
            return None, {"pages": doc.page_count, "encrypted": True}
        info = doc.metadata or {}
        # Sample a few pages spread through the book for the text check.
        n = doc.page_count
        picks = sorted({min(n - 1, i * max(1, n // TEXT_SAMPLE_PAGES)) for i in range(TEXT_SAMPLE_PAGES)}) if n else []
        text = "".join(doc[i].get_text("text") for i in picks)
        letters = sum(1 for c in text if not c.isspace())
        if letters < 40:
            kind = "none"  # scanned, image-only
        elif any("\u0B80" <= c <= "\u0BFF" for c in text):
            kind = "tamil"  # proper Unicode Tamil
        else:
            kind = "other"  # Latin text, or a legacy Tamil font that maps to Latin letters
        meta = {
            "title": (info.get("title") or "").strip() or None,
            "author": (info.get("author") or "").strip() or None,
            "pages": n,
            "text": kind,
        }
        img = None
        if n:
            page = doc[0]
            zoom = (TARGET_HEIGHT * 2) / max(page.rect.height, 1)
            pix = page.get_pixmap(matrix=pymupdf.Matrix(zoom, zoom), alpha=False)
            img = Image.frombytes("RGB", (pix.width, pix.height), pix.samples)
        return img, meta


# ---------- output ----------

def save_thumb(img: Image.Image, out: Path) -> int:
    img = img.convert("RGB")
    if img.height > TARGET_HEIGHT:
        w = max(1, round(img.width * TARGET_HEIGHT / img.height))
        img = img.resize((w, TARGET_HEIGHT), Image.LANCZOS)
    tmp = out.with_suffix(".tmp")
    for quality in (82, 74, 66, 58, 50):
        buf = io.BytesIO()
        img.save(buf, "JPEG", quality=quality, optimize=True, progressive=True)
        if buf.tell() <= MAX_BYTES or quality == 50:
            tmp.write_bytes(buf.getvalue())
            os.replace(tmp, out)  # atomic: the app never sees half a file
            return buf.tell()
    return 0


RAW_SOURCES = {"epub": epub_cover, "cbz": cbz_cover, "cbr": cbr_cover, "azw3": azw3_cover,
               "mp3": audio_cover, "m4a": audio_cover, "m4b": audio_cover}


def process(book: dict, out_dir: Path, force: bool) -> dict:
    fp = book["fingerprint"]
    path = Path(book["path"])
    fmt = (book.get("format") or path.suffix.lstrip(".")).lower()
    out = out_dir / f"{fp}.jpg"
    result: dict = {"event": "item", "fileId": book.get("fileId"), "cover": None}
    img = None
    if fmt == "pdf":
        img, result["pdf"] = pdf_work(path)
    elif not out.exists() or force:
        raw = RAW_SOURCES.get(fmt, lambda _p: None)(path)
        if raw:
            img = Image.open(io.BytesIO(raw))
    if out.exists() and not force:
        result["cover"] = out.name
    elif img is not None:
        save_thumb(img, out)
        result["cover"] = out.name
    return result


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Noolagam covers and PDF checks.")
    ap.add_argument("--job", required=True, help="JSON job file, or - for stdin")
    ap.add_argument("--out", required=True, help="covers folder")
    ap.add_argument("--force", action="store_true", help="remake covers that already exist")
    args = ap.parse_args(argv)

    low_priority()
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    text = sys.stdin.read() if args.job == "-" else Path(args.job).read_text(encoding="utf-8")
    covers = no_cover = failed = 0
    for book in json.loads(text):
        try:
            r = process(book, out_dir, args.force)
        except Exception as e:  # one bad file must not stop the batch
            r = {"event": "item", "fileId": book.get("fileId"), "cover": None, "error": f"{type(e).__name__}: {e}"}
        emit(**r)
        if "error" in r:
            failed += 1
        elif r["cover"]:
            covers += 1
        else:
            no_cover += 1
    emit(event="finished", covers=covers, noCover=no_cover, failed=failed)
    return 0


if __name__ == "__main__":
    sys.exit(main())
