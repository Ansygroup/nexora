"use client";
import { useEffect, useState } from "react";
import { useTranslations } from "next-intl";
import type { Approval, Me } from "@nexora/api-client";
import { useRouter } from "@/i18n/routing";
import { api } from "@/lib/api";

export function Dashboard() {
  const t = useTranslations();
  const router = useRouter();
  const [me, setMe] = useState<Me | null>(null);
  const [approvals, setApprovals] = useState<Approval[]>([]);

  useEffect(() => {
    let live = true;
    (async () => {
      const r = await api.GET("/me");
      if (!live) return;
      if (r.response.status === 401 || !r.data) {
        router.replace("/login");
        return;
      }
      setMe(r.data);
      const a = await api.GET("/approvals", { params: { query: { status: "pending" } } });
      if (live && a.data) setApprovals((a.data as { items: Approval[] }).items ?? []);
    })();
    return () => {
      live = false;
    };
  }, [router]);

  async function logout() {
    await api.POST("/auth/logout");
    router.replace("/login");
  }

  if (!me) return <p className="muted">…</p>;
  return (
    <section className="card wide">
      <h1>{t("dashboard.title")}</h1>
      <p>{t("dashboard.welcome", { name: me.user.name ?? me.user.email })}</p>
      <div className="grid">
        <div>
          <div className="muted">{t("dashboard.tenant")}</div>
          <strong>{me.tenant.name}</strong>
        </div>
        <div>
          <div className="muted">{t("dashboard.role")}</div>
          <strong>{me.role}</strong>
        </div>
      </div>
      <p className="muted">{t("dashboard.empty")}</p>
      <h2>{t("dashboard.approvals")}</h2>
      {approvals.length === 0 ? <p className="muted">{t("dashboard.noApprovals")}</p> : <ul>{approvals.map((a) => <li key={a.id}>{a.action}</li>)}</ul>}
      <button className="btn" style={{ maxWidth: 220 }} onClick={logout}>
        {t("nav.logout")}
      </button>
    </section>
  );
}
