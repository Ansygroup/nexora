# NEXORA

**عربي:** NEXORA موقع عربي ("اعرف موقعك. حدد خطوتك.") يعمل كـ Cloudflare Worker مع قاعدة بيانات D1. يفحص المواقع ويقارنها بالمنافسين ويطلع تقارير (HTML/PDF)، مع حسابات مستخدمين، ومراقبة أسبوعية، وحدود استخدام.
هذا المستودع منسوخ من النسخة المنشورة فعلياً بتاريخ 29 نوفمبر 2026 (الإصدار 13). قبل كذا كان الكود موجود بس في Cloudflare.

**English:** NEXORA is an Arabic site-audit app ("know your site, decide your next step") running as a Cloudflare Worker with a D1 database: site audits, competitor comparison, HTML/PDF reports, accounts, weekly monitoring, rate limits.
This repo was synced from the live deployment on 2026-11-29 (version 13, deployed 2026-11-28 22:07 UTC). Before this, the code existed only in Cloudflare.

## Layout
- `src/index.js` + `src/index.js.map` — the **exact deployed bundle** and its source map. This is what runs live.
- `source/` — original source files **reconstructed from the source map** (`sourcesContent`): `worker/src/*`, `packages/site-audit`, `packages/report`. Third-party code (`arabic-persian-reshaper`, `bidi-js`) was left out; install from npm if you rebuild. The original `package.json`/build script were not in the deploy, so versions and the bundler command are unknown.
- `schema.sql` — D1 schema (13 tables, 13 indexes), structure only, no data.
- `wrangler.jsonc` — config matching live: D1 binding `DB` → `nexora`, cron `0 6 * * MON` (Mondays 06:00 UTC), custom domain `nexora.ivo.us.ci`, workers.dev off.

## Deploy
```bash
npm i -g wrangler
wrangler deploy        # deploys src/index.js as-is
```

## Bindings / secrets (names only)
- `DB` (D1) — bound on live.
- `EMAIL` (send_email binding) and `EMAIL_FROM` (var) — **not bound on live**, so alert and password-reset emails are most likely not being sent. Add them in `wrangler.jsonc` with a verified sending domain to enable email.
- No secret values are required.
