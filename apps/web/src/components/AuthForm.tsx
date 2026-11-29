"use client";
import { useState } from "react";
import { useLocale, useTranslations } from "next-intl";
import { Link, useRouter } from "@/i18n/routing";
import { api } from "@/lib/api";

export function AuthForm({ mode }: { mode: "login" | "signup" }) {
  const t = useTranslations("auth");
  const locale = useLocale() as "ar" | "en";
  const router = useRouter();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function onSubmit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const f = new FormData(e.currentTarget);
    const email = String(f.get("email") ?? "");
    const password = String(f.get("password") ?? "");
    const res =
      mode === "signup"
        ? await api.POST("/auth/signup", {
            body: { email, password, name: String(f.get("name") ?? "") || undefined, tenant_name: String(f.get("tenant_name") ?? ""), tenant_kind: "business", locale },
          })
        : await api.POST("/auth/login", { body: { email, password } });
    setBusy(false);
    if (res.error || !res.data) {
      setError(res.response.status === 429 ? t("rateLimited") : (res.error as { detail?: string } | undefined)?.detail ?? t("error"));
      return;
    }
    router.push("/dashboard");
  }

  return (
    <form className="card" onSubmit={onSubmit} noValidate>
      <h1>{mode === "signup" ? t("signupTitle") : t("loginTitle")}</h1>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {mode === "signup" && (
        <>
          <label className="field">
            {t("name")}
            <input name="name" autoComplete="name" maxLength={120} />
          </label>
          <label className="field">
            {t("tenantName")}
            <input name="tenant_name" required maxLength={120} />
          </label>
        </>
      )}
      <label className="field">
        {t("email")}
        <input name="email" type="email" required autoComplete="email" dir="ltr" />
      </label>
      <label className="field">
        {t("password")}
        <input name="password" type="password" required minLength={10} autoComplete={mode === "signup" ? "new-password" : "current-password"} dir="ltr" />
        {mode === "signup" && <small className="muted">{t("passwordHint")}</small>}
      </label>
      <button className="btn" type="submit" disabled={busy}>
        {mode === "signup" ? t("submitSignup") : t("submitLogin")}
      </button>
      <p className="muted">
        {mode === "signup" ? t("haveAccount") : t("noAccount")}{" "}
        <Link href={mode === "signup" ? "/login" : "/signup"}>{mode === "signup" ? t("submitLogin") : t("submitSignup")}</Link>
      </p>
    </form>
  );
}
