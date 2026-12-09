import { memo } from "react";
import type { ItemRow } from "../lib/api";

// Muted cover colours from the mockups. Until the thumbnail utility has made a
// real cover, each book gets a stable colour from its fingerprint.
const PALETTE = [
  "#7A2E2E", "#5E2E5A", "#2F4B7A", "#3D6B4F", "#6B4A2F", "#8A5A14",
  "#2E5E6B", "#4B3D6B", "#1D5A8A", "#55524C", "#6B2F3D", "#4F5E2E",
];

function colourFor(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) | 0;
  return PALETTE[Math.abs(h) % PALETTE.length];
}

const BADGE_LABEL: Record<string, [string, string]> = {
  drm: ["DRM", "danger"],
  legacy_tamil: ["Legacy font", "warn"],
  image_only: ["Image only", "warn"],
  error: ["Error", "danger"],
};

type Props = { item: Pick<ItemRow, "id" | "title" | "authors" | "format" | "status" | "badges" | "fingerprint" | "kind" | "tracks">; offline?: boolean };

export const Cover = memo(function Cover({ item, offline }: Props) {
  const badges = item.badges ? item.badges.split(",").filter(Boolean) : [];
  return (
    <div className="cover" style={{ background: colourFor(item.fingerprint ?? String(item.id)) }}>
      <div className="cover-author">{item.authors || (item.kind === "audiobook" ? "Audiobook" : "")}</div>
      <div className="cover-title" lang={/[஀-௿]/.test(item.title) ? "ta" : undefined}>
        {item.title}
      </div>
      <div className="badges">
        <span className="badge">{item.format.toUpperCase()}</span>
        {item.kind === "audiobook" && item.tracks > 1 && <span className="badge">{item.tracks} tracks</span>}
        {badges.map((b) => {
          const [label, tone] = BADGE_LABEL[b] ?? [b, ""];
          return (
            <span key={b} className={`badge ${tone}`}>
              {label}
            </span>
          );
        })}
        {item.status === "missing" && <span className="badge danger">Missing</span>}
        {item.status === "error" && <span className="badge danger">Error</span>}
        {offline && item.status !== "missing" && <span className="badge warn">Offline</span>}
      </div>
    </div>
  );
});
