import { memo, useState } from "react";
import type { ItemRow } from "../lib/api";

// Muted cover colours from the mockups. Books without a cover image get a
// stable colour from their fingerprint, with the title written on it.
const PALETTE = [
  "#7A2E2E", "#5E2E5A", "#2F4B7A", "#3D6B4F", "#6B4A2F", "#8A5A14",
  "#2E5E6B", "#4B3D6B", "#1D5A8A", "#55524C", "#6B2F3D", "#4F5E2E",
];

function colourFor(key: string): string {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) | 0;
  return PALETTE[Math.abs(h) % PALETTE.length];
}

export const BADGE_LABEL: Record<string, [string, string]> = {
  drm: ["DRM", "danger"],
  legacy_tamil: ["Legacy font", "warn"],
  image_only: ["Image only", "warn"],
  error: ["Error", "danger"],
  adapted: ["Film/TV", "info"],
  linked: ["Linked", "info"],
};

export const isTamil = (s: string) => /[஀-௿]/.test(s);

type Props = {
  item: Pick<ItemRow, "id" | "title" | "authors" | "format" | "status" | "badges" | "fingerprint" | "kind" | "tracks">;
  src?: string | null;
  offline?: boolean;
};

export const Cover = memo(function Cover({ item, src, offline }: Props) {
  const [failed, setFailed] = useState(false);
  const showImage = !!src && !failed;
  const badges = item.badges ? item.badges.split(",").filter(Boolean) : [];
  return (
    <div
      className={`cover${showImage ? " has-image" : ""}`}
      style={{ background: colourFor(item.fingerprint ?? String(item.id)) }}
    >
      {showImage ? (
        <img src={src!} alt="" loading="lazy" decoding="async" draggable={false} onError={() => setFailed(true)} />
      ) : (
        <>
          <div className="cover-author">{item.authors || (item.kind === "audiobook" ? "Audiobook" : "")}</div>
          <div className="cover-title" lang={isTamil(item.title) ? "ta" : undefined}>
            {item.title}
          </div>
        </>
      )}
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
        {offline && item.status !== "missing" && <span className="badge warn">Offline</span>}
      </div>
    </div>
  );
});
