import { getTranslations, setRequestLocale } from "next-intl/server";
import { Link } from "@/i18n/routing";

export default async function Home({ params }: { params: Promise<{ locale: string }> }) {
  const { locale } = await params;
  setRequestLocale(locale);
  const t = await getTranslations();
  return (
    <section className="card">
      <h1>{t("app.name")}</h1>
      <p className="muted">{t("app.tagline")}</p>
      <p>
        <Link href="/signup">{t("nav.signup")}</Link> · <Link href="/login">{t("nav.login")}</Link>
      </p>
    </section>
  );
}
