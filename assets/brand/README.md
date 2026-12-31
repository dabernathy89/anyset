# Anyset Brand, App Icon & Favicon Assets

Canonical **Barbell "A"** mark following Anyset's locked **Field Instrument** design system (`DESIGN.md`):

- **Chassis:** `#121514` (`--bg-canvas`), `#1B201E` (`--bg-slab`), `#2F3733` (`--border-hairline`)
- **A-Frame Monogram:** `#F0EDE6` (`--text-primary`, Warm Bone)
- **Loaded Olympic Barbell:** `#FF5A1F` (`--accent-action`, Safety Orange) with `#8F2C08` tactile bottom lip

## Files

### Brand Masters (`assets/brand/`)
- `anyset-app-icon.svg` — Square Field Instrument app icon master (`512×512`)
- `anyset-app-icon-1024.png` — `1024×1024` master PNG (App Store / macOS / marketing)
- `anyset-app-icon-512.png` — `512×512` Google Play Store hi-res icon
- `anyset-maskable-512.png` — `512×512` adaptive/maskable full-bleed master (66% safe zone)
- `anyset-mark.svg` — Transparent-background mark for dark surfaces
- `anyset-mark-light.svg` — Transparent-background mark for light surfaces (`#121514` + `#FF5A1F`)
- `anyset-mark-mono.svg` — Single-color stencil mark (`currentColor`)

### Website Favicon & PWA Kit (`assets/web/`)
Copy the contents of `assets/web/` into a website's `public/` root and add to `<head>`:

```html
<link rel="icon" href="/favicon.ico" sizes="48x48">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="icon" type="image/png" sizes="32x32" href="/favicon-32x32.png">
<link rel="icon" type="image/png" sizes="16x16" href="/favicon-16x16.png">
<link rel="apple-touch-icon" sizes="180x180" href="/apple-touch-icon.png">
<link rel="manifest" href="/site.webmanifest">
<meta name="theme-color" content="#121514">
```

### Android Launcher Icons (`crates/app/android/res/`)
Wired via `android:icon="@mipmap/ic_launcher"` and `android:roundIcon="@mipmap/ic_launcher_round"` in `crates/app/AndroidManifest.xml`:
- `mipmap-anydpi-v26/ic_launcher.xml` & `ic_launcher_round.xml` — `<adaptive-icon>` with vector background, foreground, and Android 13+ `<monochrome>` layer
- `drawable/ic_launcher_{background,foreground,monochrome}.xml` — `108×108dp` Android Vector Drawables
- `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher{,_round}.png` — Legacy raster fallbacks (`48px`–`192px`)

## Regenerating Raster Assets

```bash
python3 scripts/generate-brand-assets.py
```
