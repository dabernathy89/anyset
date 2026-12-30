# Anyset

Offline-first native Android strength, hypertrophy, and hybrid/Hyrox training app built with **Anomaly's Rune** (Rust + `wgpu`), **Cloudflare Durable Objects** (embedded SQLite sync), **OpenSet**-aligned workout execution modes, and a hybrid **On-Device + Gemini Decision 2** gym equipment scanner.

## Core Principles

- **Recommend, Never Cage:** Always ready at the gym door with a recovery-aware session matching your location, equipment caps, and time budget—with instant 1-tap overrides.
- **Equipment-Constraint Aware:** Typed physical load models per location (per-hand dumbbells, barbells + plates, `1:1`/`2:1` cable stacks, **weighted & stackable resistance bands**, and Hyrox stations).
- **Field Instrument Design:** Tactile hardware-inspired mobile HUD ([DESIGN.md](DESIGN.md)), zero AI-slop gradients, grayscale-clear Long Rest vs. Short Pause timers, uncluttered Active Set + `Info`/`Swap` menus.

## Project Structure

- [PRODUCT.md](PRODUCT.md) — Product truth & core workflows
- [DESIGN.md](DESIGN.md) — Field Instrument design system (Impeccable `Operate` mode)
- [docs/architecture.md](docs/architecture.md) — Rust core, Rune Android host, Durable Objects sync, and Gemini Decision 2 vision pipeline
- [docs/roadmap.md](docs/roadmap.md) — Phased implementation plan
- [docs/wireframes/prototype.html](docs/wireframes/prototype.html) — Full interactive Field Instrument prototype
- `crates/` — Rust workspace (`domain`, `openset`, `catalog`, `engine`, `storage`, `sync`, `vision_bridge`, `app`)
- `cloudflare/` — Cloudflare Worker + SQLite-backed `UserLiftingDO` + Gemini Decision 2 `/vision/scan` endpoint

## Attribution

Exercise data by [RepDB](https://repdb.co)
