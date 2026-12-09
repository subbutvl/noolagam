import { invoke } from "@tauri-apps/api/core";

export type GroupType = "series" | "magazine";
export type GroupSummary = {
  id: number;
  type: GroupType;
  name: string;
  source: "suggested" | "manual";
  status: "suggested" | "accepted" | "rejected";
  confidence: "high" | "medium";
  count: number;
  covers: (string | null)[];
  titles: string[];
};
export type Member = {
  itemId: number;
  title: string;
  authors: string;
  kind: string;
  format: string;
  cover: string | null;
  position: number | null;
  issueDate: string | null;
};
export type GroupDetail = { id: number; type: GroupType; name: string; source: string; status: string; members: Member[] };
export type ItemGroup = { id: number; name: string; type: GroupType; status: string };

export const groupsApi = {
  list: (status?: string, kind?: GroupType) => invoke<GroupSummary[]>("list_groups", { status: status ?? null, kind: kind ?? null }),
  get: (id: number) => invoke<GroupDetail>("get_group", { id }),
  suggest: () => invoke<number>("suggest_groups"),
  accept: (ids: number[]) => invoke<void>("accept_groups", { ids }),
  remove: (id: number) => invoke<void>("remove_group", { id }),
  update: (id: number, name: string, kind: GroupType) => invoke<void>("update_group", { id, name, kind }),
  create: (kind: GroupType, name: string, itemIds: number[]) => invoke<number>("create_group", { kind, name, itemIds }),
  add: (groupId: number, itemIds: number[]) => invoke<void>("add_to_group", { groupId, itemIds }),
  removeMembers: (groupId: number, itemIds: number[]) => invoke<void>("remove_from_group", { groupId, itemIds }),
  reorder: (groupId: number, itemIds: number[]) => invoke<void>("reorder_group", { groupId, itemIds }),
  setMember: (groupId: number, itemId: number, position: number | null, issueDate: string | null) =>
    invoke<void>("set_group_member", { groupId, itemId, position, issueDate }),
  merge: (target: number, sources: number[]) => invoke<void>("merge_groups", { target, sources }),
  split: (groupId: number, itemIds: number[], name: string) => invoke<number>("split_group", { groupId, itemIds, name }),
  forItem: (itemId: number) => invoke<ItemGroup[]>("groups_for_item", { itemId }),
};

export const typeLabel = (t: GroupType) => (t === "magazine" ? "Magazine" : "Series");

/** "Book 3", "May 2023", or "" for a member's place in its group. */
export function memberLabel(m: Pick<Member, "position" | "issueDate">, type: GroupType): string {
  if (m.issueDate) {
    const [y, mo, d] = m.issueDate.split("-").map(Number);
    if (!mo) return String(y);
    const date = new Date(y, mo - 1, d || 1);
    return new Intl.DateTimeFormat("en-IN", { month: "short", year: "numeric", ...(d ? { day: "numeric" } : {}) }).format(date);
  }
  if (m.position != null) return `${type === "magazine" ? "Issue" : "Book"} ${Number.isInteger(m.position) ? m.position : m.position.toFixed(1)}`;
  return "";
}

/** Tell open screens (sidebar counts, details panel) that groups changed. */
export const groupsChanged = () => window.dispatchEvent(new Event("groups-changed"));
