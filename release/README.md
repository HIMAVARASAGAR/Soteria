# Soteria for Apple Silicon

Soteria combines a terminal coding assistant with a local security workbench.
This first native Rust beta supports macOS on Apple Silicon only. Use an arm64
installation of Node.js for npm. The executable runs directly, without Node.js,
Rust, Cargo or Bun.

```sh
npm install -g @himavarasagar/soteria@beta
soteria --version
soteria --help
soteria --trust-read-only
```

Open `/provider` to configure a model endpoint and `/model` to select a model.
Use `soteria capabilities` to check optional integrations. Only inspect systems
you are authorized to access. Review permissions before enabling writes or
running commands. Model requests can send workspace content to your provider.

This beta was tested on macOS 27.2.1 arm64. Older macOS versions, Intel Macs,
Linux and Windows are unverified. The executable is ad hoc signed and has no
Apple notarization. macOS may block downloaded executables or prompt for
Keychain access. ComputerUse is experimental and limited to window observation.
It may require Screen Recording and Accessibility permissions. Live host input
is disabled. The live GUI test and live model accounts are outside automated
verification.

Soteria-owned Rust code is covered by the included PolyForm Noncommercial
License 1.0.0. Agent-S remains Apache-2.0. Other components retain their own
terms. See `THIRD_PARTY_NOTICES.txt` and `licenses/` for details.
Run `shasum -a 256 -c SHA256SUMS` inside the unpacked directory to check files.

[Source and issue tracker](https://github.com/HIMAVARASAGAR/Soteria)
