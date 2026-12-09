import { invoke } from "@tauri-apps/api/core";

export type DupKind = "exact" | "likely";
export type DupFile = {
  fileId: number;
  itemId: number;
  title: string;
  authors: string;
  format: string;
  size: number;
  path: string;
  pages: number | null;
  addedAt: number;
  cover: string | null;
  decision: "keep" | "other_format" | null;
  online: boolean;
};
export type DupSet = { id: number; kind: DupKind; files: DupFile[] };

export const dupesApi = {
  find: () => invoke<number>("find_duplicates"),
  list: (kind: DupKind) => invoke<DupSet[]>("list_duplicates", { kind }),
  decide: (setId: number, fileId: number, decision: "keep" | "other_format" | "not_duplicate" | null) =>
    invoke<void>("decide_duplicate", { setId, fileId, decision }),
  resolveSet: (setId: number, how: "formats" | "ignore") => invoke<void>("resolve_duplicate_set", { setId, how }),
  recycle: (fileId: number) => invoke<void>("recycle_duplicate", { fileId }),
};
