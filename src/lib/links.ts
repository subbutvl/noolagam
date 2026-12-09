import { invoke } from "@tauri-apps/api/core";

export type Side = { itemId: number; title: string; people: string; cover: string | null; available: boolean };
export type Link = { id: number; active: boolean; ebook: Side; audio: Side };
export type Paired = {
  id: number;
  linkId: number;
  audioSeconds: number;
  audioChapter: string | null;
  ebookLocator: string;
  ebookLabel: string | null;
  name: string | null;
  kind: "auto" | "manual";
  createdAt: number;
};

export const linksApi = {
  forItem: (itemId: number) => invoke<Link[]>("links_for_item", { itemId }),
  link: (a: number, b: number) => invoke<number>("link_items", { a, b }),
  unlink: (linkId: number) => invoke<void>("unlink_items", { linkId }),
  addPaired: (bookmark: Omit<Paired, "id" | "createdAt">) => invoke<number>("add_paired_bookmark", { bookmark: { ...bookmark, id: 0, createdAt: 0 } }),
  listPaired: (linkId: number) => invoke<Paired[]>("list_paired_bookmarks", { linkId }),
  removePaired: (id: number) => invoke<void>("delete_paired_bookmark", { id }),
};

/** What the Read and listen screen needs to start. */
export type ListenWith = { linkId: number; audioItemId: number; audioTitle: string };

export const linksChanged = () => window.dispatchEvent(new Event("groups-changed"));
