# Release record

Every Rimefell APK that has been published, oldest first. Each one is a release asset, so the link
downloads the APK itself and not a zip. Sizes are the bytes GitHub serves for the asset and the
sha256 is GitHub's own digest of the uploaded file, so a downloaded copy can be checked against it:

    sha256sum rimefell-0.2.9.apk

| tag | released (UTC) | built from | build run | bytes | sha256 |
| --- | --- | --- | --- | --- | --- |
| rimefell-0.2.0 | 2027-01-01 15:58 | 902e8eb07b7090f514bb7b0762b34be4dbd18093 | android #13, id 53156386728 | 70,695,451 | 86ad045f243658177dd4219ff69ad9e9c65aff8abfd38f6e26dd1fc11f248d74 |
| rimefell-0.2.2 | 2027-01-01 16:56 | 4a4c45ae8e05b396311a35268ade31ac53094269 | android #22, id 53167495340 | 71,133,723 | 004120178a1f945c55b28c601ba01a6a3558d07752eb1d460b4d87c9492f7825 |
| rimefell-0.2.3 | 2027-01-01 17:15 | 249940f95167bbdd0d2e9f739ded799a6e7597b1 | android #23, id 53169528025 | 71,129,627 | f640b2b2ffa910f2775af500971ade12eb3fcc4451406793c2663af1a6cb3590 |
| rimefell-0.2.4 | 2027-01-01 17:47 | dfa0555bc99b99ccc17871209ac01d715c1ff2a6 | android #25, id 53173082943 | 71,133,723 | 0c5d794b5fcbf3878ebacd27c8a67375f6182e6f65a8072dacf2df86a0411f09 |
| rimefell-0.2.5 | 2027-01-01 18:06 | 54706b996840f8ca9ed5726ffd83da0ac4a69205 | android #26, id 53175713679 | 71,129,627 | e29b20b546d5c71c1acb8fcd23aeff2a17f2f350cdb61a36b50f385b9f4b44e1 |
| rimefell-0.2.6 | 2027-01-01 18:57 | 9832aef2a0f53d4f0cbfe3d42c03aac5b30c4e6f | android #28, id 53181579635 | 71,141,915 | 6c524ce7865acf3c01a174051038d9c6815986a4b599963730a0fcf94fa9eee1 |
| rimefell-0.2.7 | 2027-01-02 04:29 | a7d0ade1262d3cc2f57d3e74ad4057bd27eb40d7 | android #29, id 53246479226 | 71,137,819 | f7cce8124395f7d56ea6068c0fb69c433fb818ec182bc389f7975f4fd220e5d0 |
| rimefell-0.2.8 | 2027-01-02 05:03 | 775101dd7030e5dcf8315b2ccaaa0cdb073b5dcc | android #31, id 53249641638 | 70,674,971 | 5c7a3856c1eaf22ec0e9b2dd9ab34a8956deab86ab85d3e8dc8fe29934a17204 |
| rimefell-0.2.9 | 2027-01-02 06:39 | d67ce42e9e82d3b61429b96b19b256eb2752588d | android #39, id 53261361837 | 72,149,531 | e7d1058b8069778e49ec3e8dd7d178689b59c55918770957e24a063d5ab9aa43 |

0.2.1 has no release.

"Built from" is the commit the build ran on, which is the commit the APK's bytes came from. From
0.2.9 the release tag is created on that same commit, so the tag and the APK match exactly. The
earlier tags were made from the branch as it stood when the release was cut, so for those releases
the tag points at a later commit than the APK was built from. 0.2.8 is the clearest case: built on
775101dd, tagged at 0c0e652b. That is why the pipeline now reads the build run's head commit and
tags that.

## Toolchain

Every APK in the table was built with these versions. The pins live in the repository
(`packaging/android/build_apk.py`, `tools/ci/rust-version`, `.github/workflows/android.yml`) and are
installed by each build, not inherited from the runner. The pins at the first release's build commit
(902e8eb0) and at the newest (d67ce42e) are the same:

- Rust 1.99.1
- Android NDK 28.2.13676358
- Android platform 36
- target SDK 35
- minimum SDK 26 (needed for AAudio through cpal)
- build-tools 35.0.0
- JDK 25 (Temurin)
- Python 3.12
- cargo-ndk 3.5.4
- one ABI: arm64-v8a

## Signing

Every APK is signed with Rimefell's own release key. The keystore is kept in this repository's
Actions secrets (`FROST_KEYSTORE_BASE64`, `FROST_KEY_ALIAS`, `FROST_STORE_PASSWORD`,
`FROST_KEY_PASSWORD`) and is deliberately not in the tree: a keystore committed to a public
repository would let anyone sign an update that Android accepts as Rimefell. Without the secrets, a
fork or a pull request still builds, signed with a throwaway debug key, and Android refuses to
install that over a release build.

Certificate: `CN=Frost Client, O=nox theog, C=IN`, SHA-256 fingerprint
`bfbe05c7c9b722a9cf58acc68b4bae42ed0d05b9cb85fddf6b684566045d908e`.

## How a release is made

1. Dispatch the `android` workflow on `rimefell-port` with the release version (for 0.2.9, `0.2.9`).
   The version comes from that input and nowhere else, and the APK's versionName and versionCode are
   derived from it (0.2.9 is versionCode 209).
2. When the run is green, commit `release-request.json` at the repository root with the run id, the
   tag and the asset name.
3. `release.yml` downloads that run's artifacts, requires exactly one APK, reads the versionName off
   the APK with aapt and refuses to publish unless it matches the tag, refuses to touch a tag that
   already points at another commit, then publishes a pre-release whose tag is created on the build
   run's head commit.

A published APK is a pre-release, not a finished product. Nothing here records a device test, and
none is claimed.
