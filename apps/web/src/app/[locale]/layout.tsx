import type { ReactNode } from "react";
import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { NextIntlClientProvider } from "next-intl";
import { getMessages, getTranslations, setRequestLocale } from "next-intl/server";
import { dir, isLocale, locales } from "@nexora/i18n";
import { Link } from "@/i18n/routing";
import "../globals.css";

export function generateStaticParams() {
  return locales.map((locale) => ({ locale }));
}

export async function generateMetadata({ params }: { params: Promise<{ locale: string }> }): Promise<Metadata> {
  const { locale } = await params;
  const t = await getTranslations({ locale, namespace: "app" });
  return { title: t("name"), description: t("tagline") };
}

export default async function LocaleLayout({ children, params }: { children: ReactNode; params: Promise<{ locale: string }> }) {
  const { locale } = await params;
  if (!isLocale(locale)) notFound();
  setRequestLocale(locale);
  const messages = await getMessages();
  const t = await getTranslations("nav");
  const other = locale === "ar" ? "en" : "ar";
  return (
    <html lang={locale} dir={dir(locale)}>
      <head>
        <meta name="viewport" content="width=device-width, initial-scale=1" />
      </head>
      <body>
        <NextIntlClientProvider locale={locale} messages={messages}>
          <div className="shell">
            <header className="top">
              <Link href="/" locale={locale}>
                <strong>{messages.app && (messages.app as Record<string, string>).name}</strong>
              </Link>
              <nav>
                <Link href="/login">{t("login")}</Link>
                <Link href="/signup">{t("signup")}</Link>
                <Link href="/dashboard">{t("dashboard")}</Link>
                <Link href="/" locale={other}>
                  {t("language")}
                </Link>
              </nav>
            </header>
            <main>{children}</main>
          </div>
        </NextIntlClientProvider>
      </body>
    </html>
  );
}
