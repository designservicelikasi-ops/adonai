/** AEGIS design tokens. Two themes (styles.css): AEGIS AURORA (main: off-white, gold, graphite)
 *  and OBSIDIAN (secondary: deep black and gold), switched with `data-theme` on <html>.
 *  The historical token names are kept (ink = surfaces, fog = text) so every page follows:
 *  ink-950 page cream → ink-850 white panels → ink-700 hairline borders; fog-100 is the main
 *  ink-black text. Gold is reserved for primary actions, selections, progress and key figures;
 *  the deep gold (#9A7839) is used for text on white (contrast ≥ 4.5:1). */
/** A colour from the active theme (CSS variable holding "r g b"), opacity modifiers kept. */
const v = (name) => `rgb(var(--${name}) / <alpha-value>)`;

export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        ink: { 950: v("ink-950"), 900: v("ink-900"), 850: v("ink-850"), 800: v("ink-800"), 750: v("ink-750"), 700: v("ink-700"), 600: v("ink-600"), 500: v("ink-500") },
        fog: { 100: v("fog-100"), 300: v("fog-300"), 400: v("fog-400"), 500: v("fog-500") },
        aegis: { 200: v("aegis-200"), 300: v("aegis-300"), 400: v("aegis-400"), 500: v("aegis-500"), 600: v("aegis-600"), metal: "#D4AF37" },
        up: { 400: v("up-400"), 500: v("up-500") },
        down: { 400: v("down-400"), 500: v("down-500") },
        warn: { 400: v("warn-400") },
        info: { 400: v("info-400") },
      },
      fontFamily: {
        sans: ["Inter", "SF Pro Text", "-apple-system", "Segoe UI", "Roboto", "Ubuntu", "sans-serif"],
        mono: ["JetBrains Mono", "SF Mono", "Cascadia Mono", "Consolas", "DejaVu Sans Mono", "monospace"],
      },
      boxShadow: {
        panel: "0 1px 2px rgba(24,32,43,.04), 0 8px 24px -16px rgba(24,32,43,.18)",
        gold: "0 0 0 1px rgba(198,161,91,.45), 0 6px 18px -10px rgba(154,120,57,.45)",
      },
      keyframes: { pulseDot: { "0%,100%": { opacity: 1 }, "50%": { opacity: 0.35 } }, rise: { from: { opacity: 0, transform: "translateY(4px)" }, to: { opacity: 1, transform: "none" } } },
      animation: { pulseDot: "pulseDot 1.6s ease-in-out infinite", rise: "rise .25s ease-out both" },
    },
  },
  plugins: [],
};
