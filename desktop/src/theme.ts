// Theme: AEGIS AURORA (main) or OBSIDIAN (secondary). The engine stores the preference; the
// local copy only avoids a flash of the wrong theme at start-up.
export type Theme = "aurora" | "obsidian";

export function currentTheme(): Theme {
  return localStorage.getItem("aegis.theme") === "obsidian" ? "obsidian" : "aurora";
}

export function applyTheme(t: Theme) {
  document.documentElement.dataset.theme = t;
  localStorage.setItem("aegis.theme", t);
}
