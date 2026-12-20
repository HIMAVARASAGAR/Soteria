# Native beta releases

## Provenance review

The distribution boundary is the Rust source tree at the release commit and the allowlisted files in each binary package. Neither archive bundles Git history, the legacy runtime, a copy of the TypeScript reference tree, or a checkout of any external application.

- The initial snapshot (`e5db288`), `legacy` (`52d183e`) and the integration baseline (`b9f8120f`) have notices that distinguish proprietary Claude Code from contributor modifications. The original and legacy notices are retained under `licenses/`. Their exceptions apply to their respective snapshots. We do not rely on permission to distribute proprietary source. Prior MIT grants are unaffected.
- For beta.1, the audit compared Rust and Objective-C files against those reference trees using literal strings, ordered seven-token windows, identifier normalization and manual inspection of matching source and history. The original 187 spinner entries and eight completion entries matched in order. Both collections and the displayed outcome labels were replaced. The retry guard was reimplemented around per-tool, per-file and cross-tool counts. Provider messages, request-size help, and overlapping command and scanner patterns were reviewed and updated. Remaining matches included API field names, model identifiers, URLs, command aliases, short error classifiers and standard data formats. Preserve compatibility without copying legacy prose or implementation.
- The integration history traces the memory store, repository index, approvals, untrusted content handling, workbench and theme additions to Soteria commits `ce192871`, `6e84cabe`, `259ecbdb`, `45f07e45`, `3e63754f` and `f7c6f8d9`. The migration ledger records the references used. The audit is specific to this candidate and makes no clearance claim about the historical branch.
- The [scoped MIT terms](LICENSE) cover the designated first-party Rust. The [prior license](licenses/PolyForm-Noncommercial-1.0.0.txt) is the [official PolyForm Noncommercial 1.0.0 text](https://polyformproject.org/licenses/noncommercial/1.0.0.txt) (SHA-256 `ffcca38841adb694b6f380647e15f17c446a4d1656fed51a1e2041d064c94cc8`). It applied to Soteria-owned Rust in earlier releases. Agent-S's root and S4 licenses matched Git blob `f49a4e16e68b128803cc2dcea614603632b04eac`. The crate retains the Apache license, modification notice and [traceability inventory](AGENT_S_TRACEABILITY.md). The additional Cua, Hybrid-Computer-Use and OpenComputer MIT texts preserve upstream credits.
- The macOS graph includes build dependencies and procedural macros. See the generated `licenses/Cargo.txt` for exact versions and license texts, including AWS-LC, Unicode and embedded notices. The Rust toolchain supplies its own standard library notices. The unmodified MPL library has a source link in [third-party notices](THIRD_PARTY_NOTICES.txt). Check this link, the SQLite dedication and syntect assets on dependency updates. syntect 5.3.0 corresponds to `trishume/syntect@e4670846ecf16d8832db6c43d531bec466214e27`. Its submodules and embedded syntax notices are reflected in `licenses/syntect/`.

## Prepare and verify

Use an Apple Silicon Mac with Rust and rust-docs, Clippy, rustfmt, Apple command-line tools, Python 3.12+, arm64 npm, Gitleaks and GitHub CLI. The macOS bridge links native frameworks. Intel hardware and Linux and Windows execution environments were unavailable for qualification. Do not add a target until the native binary, packaging and install checks pass there.

1. Review the provenance of new code, assets and dependencies. Stop publication for unresolved rights. Update the workspace version and `release/package.json`, refresh only the workspace lock entries and update the README and release notes.
2. Run `scripts/verify-beta.sh` followed by `python3 scripts/package-beta.py`. The first script builds in `target/beta` with remapped paths. The second checks the locked graph, assembles files in a temporary directory, compares archive members byte for byte, verifies the executable signature, and runs help and version checks after a disposable offline installation. Inspect the file list, license index and checksums under `target/dist/<version>`. Never publish from the repository root or manifest directory.
3. Stage only reviewed files. Run `git diff --cached --check` and `gitleaks git --staged --redact`. Check the entire tracked snapshot and executable strings for secrets. Commit only after resolving findings. Repeat verification after source or packaging edits.
4. Record the current npm tags and legacy branch SHA. Ensure the working tree matches the checked commit. Push main by fast-forward only. Run the following from the repository root after reviewing the exact output files.

```sh
set -eu
version=$(node -p "require('./release/package.json').version")
commit=$(git rev-parse HEAD)
out="target/dist/$version"
(cd "$out" && shasum -a 256 -c SHA256SUMS)
gh release create "v$version" --target "$commit" --prerelease --latest=false \
  --title "Soteria v$version · Native Rust beta" --notes-file release/README.md \
  "$out/soteria-v$version-darwin-arm64.tar.gz" "$out/himavarasagar-soteria-$version.tgz" "$out/SHA256SUMS"
npm publish "$out/himavarasagar-soteria-$version.tgz" --access public --tag beta --ignore-scripts
npm view @himavarasagar/soteria dist-tags --json
gh release view "v$version" --json isPrerelease,assets,targetCommitish
```

Compare the registry integrity to the local tarball, download the release assets to a fresh directory and verify SHA256SUMS. Confirm the tag resolves to the reviewed commit, the existing GitHub latest release and npm latest remain unchanged, and legacy still points to its original SHA. If npm needs a second factor, complete the interactive prompt without recording authentication material. Resume only the unfinished step after a partial publication.
