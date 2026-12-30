<p align="center">
  <img src=".github/banner.svg" alt="file0 — content plane" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/content%20plane-4f46e5?style=flat-square&labelColor=4f46e5" alt="content plane">&nbsp;
  <img src="https://img.shields.io/badge/license-MPL--2.0-2563eb?style=flat-square" alt="MPL-2.0">&nbsp;
  <img src="https://img.shields.io/badge/deploy-self--hosted-16a34a?style=flat-square" alt="self-hosted">&nbsp;
  <img src="https://img.shields.io/badge/stack-Rust%20·%20React-475569?style=flat-square" alt="Rust · React">&nbsp;
  <a href="https://github.com/forkable-co/suite"><img src="https://img.shields.io/badge/%E2%AC%A2%20forkable%20suite-4f46e5?style=flat-square&labelColor=0b1020" alt="part of the forkable suite"></a>
</p>

The starting point for a new [forkable-co](https://github.com/forkable-co) **0-suite** app. Click
**“Use this template”**, and your repo is born compliant with the shared standards and CI.

## What you get out of the box

- **`AGENTS.md`** (+ **`CLAUDE.md`** symlink) — the [0-contrib](https://github.com/forkable-co/0-contrib)
  standards, generated. AI tools auto-ingest it; **don't hand-edit it** (CI will fail).
- **`.agents-this-repo.md`** — your app's own `## This repository` section, appended on render.
- **`.0-contrib-ref`** — the 0-contrib commit you render against (pinned).
- **`.github/workflows/agents.yml`** — the drift gate: re-renders against the pin and fails the PR on drift.
- **`.github/workflows/bump-agents.yml`** — weekly PR when the standards advance.

## First steps after creating from this template

```sh
# clone 0-contrib alongside your new repo
git clone https://github.com/forkable-co/0-contrib ../0-contrib

# 1. edit .agents-this-repo.md — rename the heading, fill in stack + commands
# 2. re-render and pin
../0-contrib/scripts/render-agents.sh > AGENTS.md
git -C ../0-contrib rev-parse HEAD > .0-contrib-ref
ln -sf AGENTS.md CLAUDE.md

git add -A && git commit -m "chore: initialise 0-suite standards"
```

Then build your app. Pull shared plumbing from [0-libs](https://github.com/forkable-co/0-libs)
(`zero-tenant`, `zero-auth`, …) rather than reinventing auth/tenancy — see the standards’ *Shared code* rule.

MPL-2.0.

## Part of the forkable suite

`file0` is one piece of the **[forkable suite](https://github.com/forkable-co/suite)** — a self-hostable alternative to Microsoft&nbsp;365 / Google&nbsp;Workspace, built for NGOs and the social sector. One sign-in (Keycloak), one content plane (file0), your server.

[suite](https://github.com/forkable-co/suite) · [gateway](https://github.com/forkable-co/gateway) · [id0](https://github.com/forkable-co/id0) · [word0](https://github.com/forkable-co/word0) · [grid0](https://github.com/forkable-co/grid0) · [pdf0](https://github.com/forkable-co/pdf0) · [plan0](https://github.com/forkable-co/plan0) · [type0](https://github.com/forkable-co/type0)
