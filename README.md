# Anyset

Offline-first native Android strength, hypertrophy, cardio, plyometrics, and conditioning training app (supporting hybrid/race prep such as Hyrox) built with **Anomaly's Rune** (Rust + `wgpu`), **Cloudflare Durable Objects** (embedded SQLite sync), **OpenSet**-aligned workout execution modes, and a **Gemini Decision 2** gym equipment scanner.

## Core Principles

- **Recommend, Never Cage:** Always ready at the gym door with a recovery-aware session matching your location, equipment caps, and time budget—with instant 1-tap overrides.
- **Equipment-Constraint Aware:** Typed physical load models per location (per-hand dumbbells, barbells + plates, `1:1`/`2:1` cable stacks, **weighted & stackable resistance bands**, and cardio & conditioning stations).
- **Field Instrument Design:** Tactile hardware-inspired mobile HUD ([DESIGN.md](DESIGN.md)), zero AI-slop gradients, grayscale-clear Long Rest vs. Short Pause timers, uncluttered Active Set + `Info`/`Swap` menus.

## Project Structure

- [PRODUCT.md](PRODUCT.md) — Product truth & core workflows
- [DESIGN.md](DESIGN.md) — Field Instrument design system (Impeccable `Operate` mode)
- [docs/architecture.md](docs/architecture.md) — Rust core, Rune Android host, Durable Objects sync, and Gemini Decision 2 vision pipeline
- [docs/roadmap.md](docs/roadmap.md) — Phased implementation plan
- [docs/wireframes/prototype.html](docs/wireframes/prototype.html) — Full interactive Field Instrument prototype
- `crates/` — Rust workspace (`domain`, `openset`, `catalog`, `engine`, `storage`, `sync`, `vision_bridge`, `app`)
- `cloudflare/` — Cloudflare Worker + SQLite-backed `UserLiftingDO` + Gemini Decision 2 `/vision/scan` endpoint

## Self-Hosting & Configuration

Anyset contains **no hardcoded personal domains, account IDs, or API keys**. Everything account-specific lives in gitignored local config or Cloudflare Worker secrets:

### 1. Deploy the Cloudflare Worker (`cloudflare/`)
```bash
cd cloudflare
npm install
npx wrangler r2 bucket create anyset-media

# Option A: Deploy to your default *.workers.dev subdomain
npm run deploy

# Option B: Deploy to your own custom domain (gitignored local config)
cp wrangler.local.example.jsonc wrangler.local.jsonc
# Edit `pattern` and `zone_name` in wrangler.local.jsonc, then:
npm run deploy:local

# Upload runtime secrets (never committed)
npx wrangler secret put GEMINI_API_KEY
npx wrangler secret put API_AUTH_TOKEN
```

### 2. Optional: Pre-fill Your Worker URL in Local Android Builds
```bash
cp anyset.local.example.env anyset.local.env
# Set ANYSET_DEFAULT_API_URL=https://anyset-api.example.com
```
You can also leave `anyset.local.env` absent and enter your Worker URL + `API_AUTH_TOKEN` directly inside the app's **Sync & Export** sheet on-device.

### 3. Build & Test
```bash
# Rust workspace & headless Rune UI tests
cargo test --workspace

# Cloudflare Worker + SQLite Durable Object tests
cd cloudflare && npm test

# Build Android APK (requires Android SDK/NDK + rune-cli)
source scripts/android-env.sh
rune android build --release --manifest-path crates/app/Cargo.toml --abi arm64-v8a
```

### 4. Production Android Releases (GitHub Actions)
[`.github/workflows/android-release.yml`](.github/workflows/android-release.yml) builds a compact (`--release --compact`), release-signed APK with `ANYSET_DEFAULT_API_URL` explicitly blank so public releases remain self-hostable.

Configure these repository Actions secrets before tagging a release (`git tag v0.1.0 && git push origin v0.1.0`) or running **Actions → Android Production Release**:

| Secret | Required | Description |
| --- | --- | --- |
| `ANDROID_KEYSTORE_BASE64` | Yes | Base64-encoded PKCS12 release keystore (`anyset-release.keystore`) |
| `ANDROID_KEYSTORE_PASSWORD` | Yes | Keystore password |
| `ANDROID_KEY_ALIAS` | Yes | Signing key alias (e.g. `anyset-release`) |
| `ANDROID_KEY_PASSWORD` | No | Key password (defaults to `ANDROID_KEYSTORE_PASSWORD` for PKCS12) |
| `REPDB_EXERCISES_URL` | No | Optional URL to override `exercises.json` (by default the workflow runs `scripts/fetch-repdb.sh` to bundle all 708 RepDB Free Tier exercises and WebP illustrations) |

## Attribution

Exercise data by [RepDB](https://repdb.co)
