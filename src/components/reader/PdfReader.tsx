import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import { GlobalWorkerOptions, PDFDataRangeTransport, getDocument, type PDFDocumentProxy, type RenderTask } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { fileUrl, themeColors, type OpenBook, type Resolved } from "../../lib/reader";
import { pageLocator, parsePage, type Location, type ReaderHandle, type TocEntry } from "./types";

GlobalWorkerOptions.workerSrc = workerUrl;

export type Zoom = "width" | "page" | number;
const GAP = 12;
const CHUNK = 256 * 1024;

type Props = {
  book: OpenBook;
  settings: Resolved;
  zoom: Zoom;
  onPages: (n: number) => void;
  onLocation: (l: Location) => void;
  onToc: (toc: TocEntry[]) => void;
  onError: (msg: string) => void;
};

/** Read only the byte ranges pdf.js asks for, so a 500 MB PDF on a USB disk opens at once. */
function rangeTransport(fileId: number, length: number, initial: Uint8Array) {
  const t = new PDFDataRangeTransport(length, initial);
  t.requestDataRange = (begin: number, end: number) => {
    fetch(fileUrl(fileId), { headers: { Range: `bytes=${begin}-${end - 1}` } })
      .then((r) => r.arrayBuffer())
      .then((buf) => t.onDataRange(begin, new Uint8Array(buf)))
      .catch((e) => console.error("pdf range", e));
  };
  return t;
}

/** Vertical page viewer. Only pages near the screen are drawn. */
export const PdfReader = forwardRef<ReaderHandle, Props>(function PdfReader({ book, settings, zoom, onPages, onLocation, onToc, onError }, ref) {
  const scroller = useRef<HTMLDivElement>(null);
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [base, setBase] = useState<{ w: number; h: number } | null>(null); // page 1 at scale 1
  const [box, setBox] = useState({ w: 800, h: 600 });
  const [visible, setVisible] = useState<number[]>([]);
  const cb = useRef({ onPages, onLocation, onToc, onError });
  cb.current = { onPages, onLocation, onToc, onError };
  const restored = useRef(false);

  // Open the document.
  useEffect(() => {
    let task: ReturnType<typeof getDocument> | null = null;
    let cancelled = false;
    (async () => {
      try {
        const first = await fetch(fileUrl(book.fileId), { headers: { Range: `bytes=0-${CHUNK - 1}` } });
        if (!first.ok) throw new Error(await first.text());
        const initial = new Uint8Array(await first.arrayBuffer());
        const length = Number(first.headers.get("Content-Range")?.split("/")[1] ?? book.size);
        const assets = new URL("pdfjs/", location.href).href;
        task = getDocument({
          range: rangeTransport(book.fileId, length, initial),
          rangeChunkSize: CHUNK,
          disableAutoFetch: true,
          disableStream: true,
          cMapUrl: `${assets}cmaps/`,
          cMapPacked: true,
          standardFontDataUrl: `${assets}standard_fonts/`,
          wasmUrl: `${assets}wasm/`,
          iccUrl: `${assets}iccs/`,
        });
        const pdf = await task.promise;
        if (cancelled) return;
        const p1 = await pdf.getPage(1);
        const vp = p1.getViewport({ scale: 1 });
        setBase({ w: vp.width, h: vp.height });
        setDoc(pdf);
        cb.current.onPages(pdf.numPages);
        pdf
          .getOutline()
          .then(async (outline) => {
            const out: TocEntry[] = [];
            const walk = async (items: typeof outline, depth: number) => {
              for (const it of items ?? []) {
                let page: number | null = null;
                try {
                  const dest = typeof it.dest === "string" ? await pdf.getDestination(it.dest) : it.dest;
                  if (dest?.[0]) page = (await pdf.getPageIndex(dest[0])) + 1;
                } catch {
                  /* outline entry without a page */
                }
                if (page) out.push({ label: it.title, target: pageLocator(page), depth });
                await walk(it.items, depth + 1);
              }
            };
            await walk(outline, 0);
            if (!cancelled) cb.current.onToc(out);
          })
          .catch(() => {});
      } catch (e) {
        if (!cancelled) cb.current.onError(`Couldn't open this PDF: ${e instanceof Error ? e.message : String(e)}`);
      }
    })();
    return () => {
      cancelled = true;
      task?.destroy();
    };
  }, [book.fileId, book.size]);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setBox({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const scale = !base
    ? 1
    : zoom === "width"
      ? Math.max(0.2, (box.w - 48) / base.w)
      : zoom === "page"
        ? Math.max(0.2, Math.min((box.w - 48) / base.w, (box.h - GAP * 2) / base.h))
        : zoom;
  const pageW = base ? base.w * scale : 0;
  const pageH = base ? base.h * scale : 0;
  const pages = doc?.numPages ?? 0;
  const stride = pageH + GAP;

  const currentPage = useCallback(() => {
    const el = scroller.current;
    if (!el || !stride) return 1;
    return Math.min(pages, Math.max(1, Math.floor((el.scrollTop + el.clientHeight / 3) / stride) + 1));
  }, [stride, pages]);

  const scrollToPage = useCallback(
    (n: number) => {
      const el = scroller.current;
      if (el) el.scrollTop = (Math.min(Math.max(n, 1), pages) - 1) * stride;
    },
    [stride, pages],
  );

  useImperativeHandle(ref, () => ({
    next: () => scrollToPage(currentPage() + 1),
    prev: () => scrollToPage(currentPage() - 1),
    goTo: (t: string) => {
      const p = parsePage(t);
      if (p) scrollToPage(p);
    },
    goToFraction: (f: number) => scrollToPage(Math.round(f * (pages - 1)) + 1),
  }));

  // Which pages to draw, and where we are.
  const update = useCallback(() => {
    const el = scroller.current;
    if (!el || !stride || !pages) return;
    const first = Math.max(1, Math.floor(el.scrollTop / stride));
    const last = Math.min(pages, Math.ceil((el.scrollTop + el.clientHeight) / stride) + 1);
    const v: number[] = [];
    for (let p = first; p <= last; p++) v.push(p);
    setVisible((old) => (old.join() === v.join() ? old : v));
    const cur = currentPage();
    cb.current.onLocation({ locator: pageLocator(cur), percent: pages > 1 ? (cur - 1) / (pages - 1) : 1, label: `Page ${cur} of ${pages}` });
  }, [stride, pages, currentPage]);

  // Restore the saved page once, then keep the same page when zoom changes.
  const keepPage = useRef(1);
  useLayoutEffect(() => {
    if (!doc || !stride) return;
    if (!restored.current) {
      restored.current = true;
      keepPage.current = parsePage(book.locator) ?? 1;
    }
    scrollToPage(keepPage.current);
    update();
  }, [doc, stride]); // eslint-disable-line react-hooks/exhaustive-deps

  const { bg, dark } = themeColors(settings.theme);
  return (
    <div
      ref={scroller}
      className="pdf-scroll"
      style={{ background: dark ? "#2a2b2e" : settings.theme === "sepia" ? "#e9dfc6" : "#e8e6e1" }}
      onScroll={() => {
        keepPage.current = currentPage();
        update();
      }}
      tabIndex={-1}
    >
      <div style={{ height: pages * stride, position: "relative" }}>
        {doc &&
          visible.map((n) => (
            <PdfPage key={n} doc={doc} n={n} scale={scale} top={(n - 1) * stride} width={pageW} height={pageH} bg={bg} dark={dark} />
          ))}
      </div>
    </div>
  );
});

function PdfPage({ doc, n, scale, top, width, height, bg, dark }: { doc: PDFDocumentProxy; n: number; scale: number; top: number; width: number; height: number; bg: string; dark: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let task: RenderTask | null = null;
    let cancelled = false;
    doc.getPage(n).then((page) => {
      const c = canvas.current;
      if (cancelled || !c) return;
      // Fit pages of other sizes inside the same box.
      const own = page.getViewport({ scale: 1 });
      const s = Math.min(width / own.width, height / own.height);
      const vp = page.getViewport({ scale: s });
      const dpr = window.devicePixelRatio || 1;
      c.width = Math.floor(vp.width * dpr);
      c.height = Math.floor(vp.height * dpr);
      c.style.width = `${Math.floor(vp.width)}px`;
      c.style.height = `${Math.floor(vp.height)}px`;
      task = page.render({ canvas: c, viewport: vp, transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined });
      task.promise.catch(() => {});
    });
    return () => {
      cancelled = true;
      task?.cancel();
    };
  }, [doc, n, scale, width, height]);
  return (
    <div className="pdf-page" style={{ top, height, width: "100%" }} aria-label={`Page ${n}`}>
      <canvas ref={canvas} style={{ background: bg, filter: dark ? "invert(0.88) hue-rotate(180deg)" : undefined }} />
    </div>
  );
}
