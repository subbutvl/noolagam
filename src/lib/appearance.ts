// Theme (light, dark, follow Windows), text size and grid density.
// Applied to <html> as data attributes; styles.css reads them.
import { useCallback, useEffect, useState } from "react";
import { api } from "./api";

export type Theme = "light" | "dark" | "system";
export type TextSize = "small" | "medium" | "large";
export type Density = "comfortable" | "compact";

export type Appearance = { theme: Theme; textSize: TextSize; density: Density };

const DEFAULTS: Appearance = { theme: "system", textSize: "medium", density: "comfortable" };
const media = window.matchMedia("(prefers-color-scheme: dark)");

function apply(a: Appearance) {
  const root = document.documentElement;
  const dark = a.theme === "dark" || (a.theme === "system" && media.matches);
  root.dataset.theme = dark ? "dark" : "light";
  root.dataset.textSize = a.textSize;
  root.dataset.density = a.density;
  // index.html reads this before first paint, to avoid a flash of the wrong theme.
  localStorage.setItem("noolagam.theme", a.theme);
}

export function useAppearance() {
  const [appearance, setAppearance] = useState<Appearance>(() => ({
    ...DEFAULTS,
    theme: (localStorage.getItem("noolagam.theme") as Theme) || "system",
  }));

  useEffect(() => {
    api
      .getSettings()
      .then((s) =>
        setAppearance({
          theme: (s.theme as Theme) || DEFAULTS.theme,
          textSize: (s.ui_text_size as TextSize) || DEFAULTS.textSize,
          density: (s.grid_density as Density) || DEFAULTS.density,
        }),
      )
      .catch(() => {});
  }, []);

  useEffect(() => {
    apply(appearance);
    if (appearance.theme !== "system") return;
    const onChange = () => apply(appearance);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [appearance]);

  const update = useCallback((patch: Partial<Appearance>) => {
    setAppearance((prev) => ({ ...prev, ...patch }));
    if (patch.theme) api.setSetting("theme", patch.theme);
    if (patch.textSize) api.setSetting("ui_text_size", patch.textSize);
    if (patch.density) api.setSetting("grid_density", patch.density);
  }, []);

  return [appearance, update] as const;
}
