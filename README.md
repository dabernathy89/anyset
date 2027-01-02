# Anyset

Anyset is an offline-first native Android training app for strength, hypertrophy, cardio, plyometrics, conditioning, and hybrid race prep such as Hyrox. The Android client runs on Anomaly's Rune with Rust and `wgpu`. Cross-device sync uses Cloudflare Durable Objects with embedded SQLite. Workout execution modes follow OpenSet, and gym equipment scanning uses Gemini Decision 2.

## Screenshots

| Today | Active set | Long rest |
| :---: | :---: | :---: |
| <img src="assets/screenshots/today.png" alt="Today screen showing muscle recovery gauges, planned Pull workout, and split overrides" width="260"> | <img src="assets/screenshots/workout.png" alt="Active set screen for Arnold Press with per-hand dumbbell weight, rep target, steppers, and Log Set button" width="260"> | <img src="assets/screenshots/rest.png" alt="Long rest timer in Signal Teal with next-set setup preview and RIR adjustment" width="260"> |

| Exercise info | Equipment manager | Exercise swap |
| :---: | :---: | :---: |
| <img src="assets/screenshots/info.png" alt="Exercise info sheet with Start and Peak illustrations, equipment weight-cap adaptation, and form cues" width="260"> | <img src="assets/screenshots/equipment.png" alt="Equipment manager for Home Gym with dumbbell weight cap and stackable weighted bands" width="260"> | <img src="assets/screenshots/swap.png" alt="Swap exercise sheet listing ranked alternatives that avoid the dumbbell weight cap" width="260"> |

## Core principles

- The planner generates each session from your recovery state, location, equipment weight caps, and time budget. You can override any exercise or set in one tap.
- Each location profile stores typed equipment models for per-hand dumbbells, barbells with plates, `1:1` and `2:1` cable stacks, weighted stackable resistance bands, and cardio or conditioning stations.
- The interface in [DESIGN.md](DESIGN.md) separates Long Rest and Short Pause timers in grayscale and color. It places `Info` and `Swap` controls on the active set screen.

## Project structure

- [PRODUCT.md](PRODUCT.md) defines the product principles, core workflows, load models, and v1 scope.
- [DESIGN.md](DESIGN.md) specifies the Field Instrument design system, color tokens, typography, and layout rules.
- [docs/architecture.md](docs/architecture.md) documents the Rust core, Rune Android host, Durable Objects sync protocol, and Gemini Decision 2 vision pipeline.
- [docs/roadmap.md](docs/roadmap.md) tracks the phased implementation plan.
- [docs/wireframes/prototype.html](docs/wireframes/prototype.html) is an interactive HTML prototype of the Field Instrument screens.
- `crates/` holds the Rust workspace with the `domain`, `openset`, `catalog`, `engine`, `storage`, `sync`, `vision_bridge`, and `app` crates.
- `cloudflare/` holds the Cloudflare Worker, the SQLite-backed `UserLiftingDO` Durable Object, and the Gemini Decision 2 `/vision/scan` endpoint.

## Self-hosting and configuration

Store domains, API URLs, and credentials in gitignored local files and Cloudflare Worker secrets.

### 1. Deploy the Cloudflare Worker

```bash
cd cloudflare
npm install
npx wrangler r2 bucket create anyset-media

# Deploy to the default *.workers.dev subdomain
npm run deploy

# Or copy the local config template to deploy to a custom domain
cp wrangler.local.example.jsonc wrangler.local.jsonc
# Set pattern and zone_name in wrangler.local.jsonc, then run:
npm run deploy:local

# Upload runtime secrets
npx wrangler secret put GEMINI_API_KEY
npx wrangler secret put API_AUTH_TOKEN
```

`API_AUTH_TOKEN` is required: without it, the Worker refuses every request except `/health`. For `npm run dev`, put it in the gitignored `cloudflare/.dev.vars`.

### 2. Pre-fill the Worker URL in local Android builds

```bash
cp anyset.local.example.env anyset.local.env
# Set ANYSET_DEFAULT_API_URL=https://anyset-api.example.com
```

This file is optional. Without it, enter your Worker URL and `API_AUTH_TOKEN` in the app's `Sync & Export` sheet.

### 3. Build and test

```bash
# Run Rust workspace and headless Rune UI tests
cargo test --workspace

# Run Cloudflare Worker and SQLite Durable Object tests
cd cloudflare && npm test

# Build the Android APK with the Android SDK, Android NDK, and rune-cli
source scripts/android-env.sh
rune android build --release --manifest-path crates/app/Cargo.toml --abi arm64-v8a
```

### 4. Run on the iOS Simulator

You need macOS with Xcode, its iOS platform, and the Rust targets for iOS:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim

# Boot a Simulator device, then build, install, and launch the app
xcrun simctl boot "iPhone 17"
open -a Simulator
scripts/ios-build.sh --install
```

`scripts/ios-build.sh` runs the iOS bundler from the pinned Rune revision and passes extra flags through to it. Add `--release` for an optimized build. Run `scripts/fetch-repdb.sh` first to bundle the full exercise catalog and illustrations.

On iOS, a finished rest timer vibrates while the app is open. Completion sounds and background timer notifications are Android only for now.

### 5. Production Android releases in GitHub Actions

[`.github/workflows/android-release.yml`](.github/workflows/android-release.yml) runs a `--release --compact` build and signs the APK with an empty `ANYSET_DEFAULT_API_URL` so you configure your own server URL on the device.

Configure these GitHub Actions repository secrets before you tag a release with `git tag v0.1.0 && git push origin v0.1.0` or trigger the Android Production Release workflow from the Actions tab:

| Secret | Required | Description |
| --- | --- | --- |
| `ANDROID_KEYSTORE_BASE64` | Yes | Base64-encoded PKCS12 release keystore, such as `anyset-release.keystore`. |
| `ANDROID_KEYSTORE_PASSWORD` | Yes | Password for the release keystore. |
| `ANDROID_KEY_ALIAS` | Yes | Signing key alias, such as `anyset-release`. |
| `ANDROID_KEY_PASSWORD` | No | Password for the signing key. For PKCS12 keystores, this defaults to `ANDROID_KEYSTORE_PASSWORD`. |
| `REPDB_EXERCISES_URL` | No | Override URL for `exercises.json`. By default, the workflow runs `scripts/fetch-repdb.sh` to bundle all 708 RepDB Free Tier exercises and WebP illustrations. |

## Attribution

Exercise data by [RepDB](https://repdb.co).
