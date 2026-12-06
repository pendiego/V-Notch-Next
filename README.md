# V-Notch Next

A Windows notch / Dynamic Island style overlay, written in Rust. V-Notch Next is a fork of
[w0otdev/V-Notch](https://github.com/w0otdev/V-Notch) (Apache-2.0) with its own branding,
settings window and release pipeline.

## Download

Grab `V-Notch-Next-vX.Y.Z-windows-x64.zip` from the
[Releases](https://github.com/pendiego/V-Notch-Next/releases) page, unzip it and run `vnotch.exe`.
Windows 10 or later, x64. No installer needed.

## Build

```powershell
cd rust
cargo build --release --locked -p vnotch-app
# -> rust/target/release/vnotch.exe
```

Needs the stable Rust toolchain with the MSVC target (`x86_64-pc-windows-msvc`).
The workspace keeps the upstream layout: `Fonts/`, `Locales/`, `Services/icons/`, `Security/`,
`Tests/golden/` and `docs/` are read by the crates at compile time.

## Releases

`.github/workflows/release.yml` builds and publishes a GitHub release automatically:

- On every push to `main` or `master` it reads `version` from `rust/Cargo.toml` (`[workspace.package]`).
- If the release `v<version>` does not exist yet, it builds `vnotch.exe` in release mode with that
  version stamped in, zips it with the licence files, and publishes `v<version>`.
- To ship a new release, bump the version in `rust/Cargo.toml` (and `rust/Cargo.lock`) and push.
- It can also be started by hand from the Actions tab (`Run workflow`).

The first release is `v0.1.0`.

## Licence

Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Bundled fonts are listed in
[docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md).
