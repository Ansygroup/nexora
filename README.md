> **Published bundle, not source.** `src/index.js` is the built Worker bundle that Cloudflare serves as version #65, deployed 2026-12-05 17:14 UTC (per the deploy report). It is #64 (`3311dffe`) with one patch applied directly to the bundle: a neutral "could not confirm this is a law firm" note, and the duplicated tap-to-call line removed from Measured findings. File size 1,698,892 bytes, sha256 `8c9953eccf7beed9149184d8e131fc83fd048f0e098469f883a65ef8d113c3a7`. The previous commit holds #64 unchanged.
>
> **The authored source of the engine is not in this repo.** This bundle is the only copy of the current code, and any change is made on it directly. `source/` is an older reconstruction from 2026-11-29 and does not match it.
>
> **حزمة منشورة مش كود مصدر.** المصدر الحقيقي للمحرك مش موجود في الريبو. البندل ده هو النسخة الوحيدة، وأي تعديل بيتعمل عليه مباشرة.

# NEXORA

**عربي:** NEXORA موقع عربي ("اعرف موقعك. حدد خطوتك.") يعمل كـ Cloudflare Worker مع قاعدة بيانات D1. يفحص المواقع ويقارنها بالمنافسين ويطلع تقارير (HTML/PDF)، مع حسابات مستخدمين، ومراقبة أسبوعية، وحدود استخدام.
هذا المستودع منسوخ من النسخة المنشورة فعلياً بتاريخ 29 نوفمبر 2026 (الإصدار 13). قبل كذا كان الكود موجود بس في Cloudflare.

**English:** NEXORA is an Arabic site-audit app ("know your site, decide your next step") running as a Cloudflare Worker with a D1 database: site audits, competitor comparison, HTML/PDF reports, accounts, weekly monitoring, rate limits.
This repo was synced from the live deployment on 2026-11-29 (version 13, deployed 2026-11-28 22:07 UTC). Before this, the code existed only in Cloudflare.

## Layout
- `src/index.js` — the **exact deployed bundle**. This is what runs live. (No source map: it was removed because it no longer matched.)
- **Source of truth / المصدر الحقيقي:** `src/index.js` is the real source and matches what runs live; `source/` is an older build reconstructed from the previous source map — do not build on it. `src/index.js` هو المصدر الحقيقي والمطابق للنسخة الشغّالة، و`source/` بناء أقدم من الـsource map القديم.
- **This repo parks a build, not source:** `src/index.js` is a 1.6 MB built bundle — not reviewable, not diffable, and not rebuildable from anything in this repo; the authored sources are not here, and `source/` is only an older reconstruction from a source map.
- `source/` — original source files **reconstructed from the source map** (`sourcesContent`): `worker/src/*`, `packages/site-audit`, `packages/report`. Third-party code (`arabic-persian-reshaper`, `bidi-js`) was left out; install from npm if you rebuild. The original `package.json`/build script were not in the deploy, so versions and the bundler command are unknown.
- `schema.sql` — D1 schema (13 tables, 13 indexes), structure only, no data.
- `wrangler.jsonc` — config matching live: D1 binding `DB` → `nexora`, cron `0 6 * * MON` (Mondays 06:00 UTC), custom domain `nexora.chatora.us.ci`, workers.dev off.

## Deploy
```bash
npm i -g wrangler
wrangler deploy        # deploys src/index.js as-is
```

## Bindings / secrets (names only)
- `DB` (D1) — bound on live.
- `EMAIL` (send_email binding) and `EMAIL_FROM` (var) — **not bound on live**, so alert and password-reset emails are most likely not being sent. Add them in `wrangler.jsonc` with a verified sending domain to enable email.
- No secret values are required.
