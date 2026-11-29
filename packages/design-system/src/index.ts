// Design tokens (RTL-first). The Tailwind preset consumes the CSS variables in tokens.css.
export const tokens = {
  color: {
    brand: "#4f46e5",
    brandFg: "#ffffff",
    bg: "#0b1020",
    surface: "#ffffff",
    text: "#0f172a",
    muted: "#64748b",
    danger: "#dc2626",
    success: "#16a34a",
  },
  radius: { sm: "6px", md: "10px", lg: "16px" },
  font: { ar: "'IBM Plex Sans Arabic', 'Noto Sans Arabic', system-ui, sans-serif", en: "Inter, system-ui, sans-serif" },
} as const;
export type Tokens = typeof tokens;
