// Theme: AEGIS AURORA, OBSIDIAN or NEXUS (graphite and cyan). The engine stores the preference;
// the local copy only avoids a flash of the wrong theme at start-up.
export type Theme = "aurora" | "obsidian" | "nexus";
export const THEMES: Theme[] = ["aurora", "obsidian", "nexus"];

export function isTheme(t: unknown): t is Theme {
  return typeof t === "string" && (THEMES as string[]).includes(t);
}

export function currentTheme(): Theme {
  const t = localStorage.getItem("aegis.theme");
  return isTheme(t) ? t : "aurora";
}

export function applyTheme(t: Theme) {
  document.documentElement.dataset.theme = t;
  localStorage.setItem("aegis.theme", t);
}
