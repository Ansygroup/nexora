import ar from "./ar.json" with { type: "json" };
import en from "./en.json" with { type: "json" };

export const locales = ["ar", "en"] as const;
export type Locale = (typeof locales)[number];
export const defaultLocale: Locale = "ar";
export const dir = (l: Locale): "rtl" | "ltr" => (l === "ar" ? "rtl" : "ltr");
export const messages = { ar, en } as const;
export type Messages = typeof ar;
export const isLocale = (v: string): v is Locale => (locales as readonly string[]).includes(v);
