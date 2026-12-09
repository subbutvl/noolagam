import { invoke } from "@tauri-apps/api/core";

export type NoteKind = "highlight" | "bookmark";
export type Note = {
  id: number;
  itemId: number;
  kind: NoteKind;
  /** EPUB CFI (a range for highlights), "page:N", or seconds for audiobooks. */
  locator: string;
  label: string | null;
  quote: string | null;
  note: string | null;
  color: string;
  percent: number | null;
  createdAt: number;
};
export type NewNote = Omit<Note, "id" | "createdAt" | "note" | "color"> & { note?: string | null; color?: string };

export const COLORS: [string, string, string][] = [
  // name, highlight fill in the book, swatch label
  ["yellow", "#f7d84b", "Yellow"],
  ["green", "#8fd694", "Green"],
  ["blue", "#8cc3f5", "Blue"],
  ["pink", "#f5a3c7", "Pink"],
];
export const colorHex = (c: string) => COLORS.find(([n]) => n === c)?.[1] ?? COLORS[0][1];

export const notesApi = {
  list: (itemId: number) => invoke<Note[]>("list_notes", { itemId }),
  add: (note: NewNote) => invoke<Note>("add_note", { note }),
  update: (id: number, note: string | null, color?: string) => invoke<void>("update_note", { id, note, color: color ?? null }),
  remove: (id: number) => invoke<void>("delete_note", { id }),
};

/** Plain-text export, for pasting into a note-taking app. */
export function notesAsMarkdown(title: string, notes: Note[]): string {
  const lines = [`# ${title}`, ""];
  for (const n of notes) {
    const where = n.label ? ` (${n.label})` : "";
    if (n.kind === "bookmark") lines.push(`- Bookmark${where}${n.note ? `: ${n.note}` : ""}`);
    else {
      lines.push(`> ${(n.quote ?? "").replace(/\n+/g, " ")}`);
      if (n.note) lines.push("", n.note);
      if (where) lines.push("", `— ${n.label}`);
    }
    lines.push("");
  }
  return lines.join("\n");
}
