# GitHub Actions workflows (staged here on purpose)

`ci.yml` and `deploy.yml` belong in `.github/workflows/`. The Muse GitHub App that pushed this branch is not
allowed to write workflow files (GitHub returns 403 for `.github/workflows/*` without the `workflows`
permission), so they are staged here. To activate them, someone with write access runs:

```bash
mkdir -p .github/workflows && git mv infrastructure/ci/github-workflows/*.yml .github/workflows/
```

Paths inside the workflows are relative to the repo root, so they work unchanged after the move.
