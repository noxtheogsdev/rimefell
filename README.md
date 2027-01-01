<p align="center"><img src="assets/frost-shard-icon-512.png" width="128" alt="Frost Client"></p>

# Frost Client

A Minecraft: Java Edition launcher for Android. Frost Client runs the game natively on the phone,
with its own launcher for profiles, worlds, mods and packs.

**Frost Client is a modified version of [Starling](https://github.com/starling-client/starling)**,
modified on 1 January 2027. Starling is a Minecraft-compatible game client and launcher for
Android, built on [Sunrise](https://github.com/sunrise-org/sunrise). Frost Client is not
affiliated with Starling, Sunrise, Mojang or Microsoft.

## What is different from Starling

The application id (`com.noxtheogsdev.frost`), the name, the launcher icon, the splash screen, the
colour palette and the game folder on the phone (`Frost`), and the update check, which asks this
repository rather than Starling's. The rest is Starling's code; the full list of changes is in
[THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES).

## Licence

PolyForm Shield License 1.0.0 with the Starling Additional Terms 1.0, in [LICENSE](LICENSE). The
code that Starling took from Horizon Android before its licence change stays MIT
([LICENSES/MIT-Horizon.txt](LICENSES/MIT-Horizon.txt)).

In short: Frost Client is free, its source is public, and it stays that way. No ads, no paid
features, no sign-up to get it. It is based on Starling and says so, and it does not use
Starling's logo, icon, update or sign-in services. Donations are fine; nothing in the app may ask
for money or unlock anything for it.

Every third-party copyright line and licence is in [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Build

See Starling's build instructions; the commands are unchanged, and the APK comes out as
`Frost Client` with the id above.

Requirements: the Rust version in `tools/ci/rust-version` with the `rust-src` component and the
`aarch64-linux-android` target, [cargo-ndk](https://github.com/bbqsrc/cargo-ndk), the Android SDK
(build-tools 35.0.0, platform 36, NDK 28.2.13676358), a JDK 25 and Python 3.10 or newer.

```sh
python packaging/android/build_apk.py     # the APK lands in target/android/
```

## Brand

The mark is the Frost Shard: an original splinter of ice on navy (#0E1B33), white with a #7FD3FF
facet. Assets live in [`assets/`](assets/).

---

Not affiliated with Mojang Studios or Microsoft. "Minecraft" is a trademark of Mojang Synergies AB.
