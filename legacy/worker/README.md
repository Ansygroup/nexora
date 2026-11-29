# legacy/worker — the current live NEXORA Cloudflare Worker (reference only)

This is the code that runs on nexora.ivo.us.ci today (Cloudflare Worker JS + D1). It is kept as the
reference for parity tests (site-audit JS vs Rust) and the D1 → Postgres migration. **Nothing here is
deployed from this repo**, and nothing in the new monorepo touches the live worker or its D1.

Contents (byte-identical copies of the files on `main` at the time of the Phase 0 branch):

| here | copied from repo root |
|---|---|
| `source/**` | `source/**` (recovered readable sources) |
| `wrangler.jsonc`, `schema.sql`, `.dev.vars.example` | same names at root |
| `README.live.md` | `README.md` |

`SHA256SUMS` covers every file in this folder (`sha256sum -c SHA256SUMS`).

The deployed bundle `src/index.js` (1.6 MB) and its source map (1.8 MB) are **not duplicated** here, to keep
the PR small; `ROOT_BUNDLE.sha256` pins them (`sha256sum -c ROOT_BUNDLE.sha256` from this folder). The
roadmap's "move to legacy/worker" (NX-001) becomes a plain `git mv src source wrangler.jsonc schema.sql legacy/worker/`
once this branch is merged and nobody deploys from the repo root any more.
