# anyset-app

A cross-platform Rune application for desktop and Android.

## Develop

```sh
rune dev
```

Edit `src/view.rs` to see live updates. Struct/state or signature changes automatically trigger a rebuild and relaunch.

## Android

```sh
rune android build --abi x86_64
rune android run
```

## Verify

```sh
rune check
cargo test
cargo run -- --snap preview.png --scene on
```

## Rune pin

Pinned to Rune `dev` revision `a0fe85fd88fa`. Update `rune` and every `[patch.crates-io]` entry together, then run `rune check --pins-only`.
