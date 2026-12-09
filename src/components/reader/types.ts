export type Location = {
  /** Saved as is: an EPUB CFI, or "page:N" for PDFs and comics. */
  locator: string;
  /** 0 to 1 through the book, when known. */
  percent: number | null;
  /** Chapter name or "Page 12 of 300". */
  label: string | null;
};

export type TocEntry = { label: string; target: string; depth: number };

/** What the reader frame can ask a viewer to do. */
export type ReaderHandle = {
  next: () => void;
  prev: () => void;
  goTo: (target: string) => void;
  goToFraction?: (f: number) => void;
};

export const pageLocator = (page: number) => `page:${page}`;
export const parsePage = (locator: string | null): number | null => {
  const m = locator?.match(/^page:(\d+)$/);
  return m ? Number(m[1]) : null;
};

/** Text selected in an ebook; x and y are relative to the reader body. */
export type Selection = { locator: string; text: string; x: number; y: number; clear: () => void };
