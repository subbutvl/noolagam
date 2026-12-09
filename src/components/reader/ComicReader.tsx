import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from "react";
import { pageUrl, type OpenBook } from "../../lib/reader";
import { pageLocator, parsePage, type Location, type ReaderHandle } from "./types";

export type ComicMode = { spread: "single" | "double"; rtl: boolean; fit: "height" | "width" };

type Props = {
  book: OpenBook;
  mode: ComicMode;
  onLocation: (l: Location) => void;
};

/**
 * Comic pages straight from the archive. Double mode shows the cover alone,
 * then pairs. Right-to-left puts the next page on the left and swaps the keys.
 */
export const ComicReader = forwardRef<ReaderHandle, Props>(function ComicReader({ book, mode, onLocation }, ref) {
  const total = book.pages ?? 0;
  const [page, setPage] = useState(() => Math.min(Math.max((parsePage(book.locator) ?? 1) - 1, 0), Math.max(total - 1, 0)));
  const scroller = useRef<HTMLDivElement>(null);
  const cb = useRef(onLocation);
  cb.current = onLocation;

  // In double mode, page 0 is alone; pairs start at odd pages (1-2, 3-4…).
  const shown = mode.spread === "double" && page > 0 ? [page % 2 === 1 ? page : page - 1] : [page];
  if (mode.spread === "double" && shown[0] > 0 && shown[0] + 1 < total) shown.push(shown[0] + 1);
  const step = (dir: 1 | -1) => {
    setPage((p) => {
      if (mode.spread === "double") {
        const start = p === 0 ? 0 : p % 2 === 1 ? p : p - 1;
        const next = dir === 1 ? (start === 0 ? 1 : start + 2) : start <= 1 ? 0 : start - 2;
        return Math.min(Math.max(next, 0), total - 1);
      }
      return Math.min(Math.max(p + dir, 0), total - 1);
    });
  };

  useImperativeHandle(ref, () => ({
    next: () => step(1),
    prev: () => step(-1),
    goTo: (t: string) => {
      const p = parsePage(t);
      if (p) setPage(Math.min(Math.max(p - 1, 0), total - 1));
    },
    goToFraction: (f: number) => setPage(Math.round(f * (total - 1))),
  }));

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
    const last = shown[shown.length - 1];
    cb.current({
      locator: pageLocator(page + 1),
      percent: total > 1 ? last / (total - 1) : 1,
      label: shown.length > 1 ? `Pages ${shown[0] + 1}–${last + 1} of ${total}` : `Page ${page + 1} of ${total}`,
    });
    // Load the next pages in the background.
    for (let i = last + 1; i <= Math.min(last + 3, total - 1); i++) new Image().src = pageUrl(book.fileId, i);
  }, [page, mode.spread, total, book.fileId]); // eslint-disable-line react-hooks/exhaustive-deps

  const imgs = mode.rtl ? [...shown].reverse() : shown;
  return (
    <div
      ref={scroller}
      className={`comic-scroll fit-${mode.fit}${shown.length > 1 ? " spread" : ""}`}
    >
      <div className="comic-pages">
        {imgs.map((n) => (
          <img key={n} src={pageUrl(book.fileId, n)} alt={`Page ${n + 1}`} draggable={false} />
        ))}
      </div>
    </div>
  );
});
