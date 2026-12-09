"""Run with: python utilities/extract/test_extract.py  (pytest works too)"""

import contextlib
import io
import json
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import noolagam_extract as t  # noqa: E402
import pymupdf  # noqa: E402
from PIL import Image  # noqa: E402


def _png(w=600, h=900, colour=(14, 107, 103)) -> bytes:
    buf = io.BytesIO()
    Image.new("RGB", (w, h), colour).save(buf, "PNG")
    return buf.getvalue()


def _pdf(path: Path, text: str | None, title: str = "") -> None:
    doc = pymupdf.open()
    page = doc.new_page()
    if text:
        page.insert_text((72, 72), text)
    else:
        page.draw_rect(pymupdf.Rect(50, 50, 300, 400), color=(0, 0, 0), fill=(0.2, 0.4, 0.4))
    doc.set_metadata({"title": title, "author": "Test Author"})
    doc.save(path)


def run(job: list, out: Path) -> list[dict]:
    jf = out.parent / "job.json"
    jf.write_text(json.dumps(job))
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        assert t.main(["--job", str(jf), "--out", str(out)]) == 0
    return [json.loads(line) for line in buf.getvalue().splitlines()]


def test_covers_and_pdf_checks():
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        cbz = d / "comic.cbz"
        with zipfile.ZipFile(cbz, "w") as z:
            z.writestr("page10.png", _png(colour=(0, 0, 0)))
            z.writestr("page2.png", _png())
        epub = d / "book.epub"
        with zipfile.ZipFile(epub, "w") as z:
            z.writestr("META-INF/container.xml",
                       '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>')
            z.writestr("OEBPS/content.opf",
                       '<package><metadata><meta name="cover" content="c"/></metadata>'
                       '<manifest><item id="c" href="img/front.png"/></manifest></package>')
            z.writestr("OEBPS/img/front.png", _png())
        text_pdf, scan_pdf = d / "text.pdf", d / "scan.pdf"
        _pdf(text_pdf, "Pride and Prejudice. It is a truth universally acknowledged...", title="Pride and Prejudice")
        _pdf(scan_pdf, None)
        out = d / "covers"
        lines = run([
            {"fileId": 1, "fingerprint": "aaa", "path": str(cbz), "format": "cbz"},
            {"fileId": 2, "fingerprint": "bbb", "path": str(epub), "format": "epub"},
            {"fileId": 3, "fingerprint": "ccc", "path": str(d / "missing.epub"), "format": "epub"},
            {"fileId": 4, "fingerprint": "ddd", "path": str(text_pdf), "format": "pdf"},
            {"fileId": 5, "fingerprint": "eee", "path": str(scan_pdf), "format": "pdf"},
        ], out)
        by_id = {r.get("fileId"): r for r in lines if r["event"] == "item"}
        for fp in ("aaa", "bbb", "ddd", "eee"):
            p = out / f"{fp}.jpg"
            assert p.exists() and p.stat().st_size <= t.MAX_BYTES, fp
            assert Image.open(p).height == t.TARGET_HEIGHT
        # Natural order: page2 comes before page10, so the comic cover is not black.
        assert Image.open(out / "aaa.jpg").getpixel((10, 10))[1] > 50
        assert "error" in by_id[3] and not (out / "ccc.jpg").exists()
        assert by_id[4]["pdf"] == {"title": "Pride and Prejudice", "author": "Test Author", "pages": 1, "text": "other"}
        assert by_id[5]["pdf"]["text"] == "none"
        assert lines[-1] == {"event": "finished", "covers": 4, "noCover": 0, "failed": 1}


if __name__ == "__main__":
    test_covers_and_pdf_checks()
    print("ok")
