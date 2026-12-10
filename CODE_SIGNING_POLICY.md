# Code signing policy

## Today: not signed, but verifiable

`ivred.exe` is not code-signed. Signing certificates cost money and IVRed is
a free project, so Windows SmartScreen may warn the first time you run it
("Windows protected your PC"). Before clicking **More info → Run anyway**,
check that the zip is the one this repository built:

1. **Checksum.** Each release has a `.sha256` file next to the zip. In
   PowerShell, in the folder holding both:

   ```powershell
   $zip = ".\ivred-vX.Y.Z-windows-x64.zip"
   (Get-FileHash $zip -Algorithm SHA256).Hash -eq (Get-Content "$zip.sha256").Split(" ")[0]
   ```

   `True` means the zip matches the published checksum.

2. **Build provenance.** From v3.0.0-rc2 on, every release zip has a signed
   attestation made by GitHub when the release workflow built it. With the
   [GitHub CLI](https://cli.github.com):

   ```
   gh attestation verify ivred-vX.Y.Z-windows-x64.zip --repo ativybrooks/ivred
   ```

   It succeeds only if the zip was built by
   [`.github/workflows/release.yml`](.github/workflows/release.yml) in this
   repository, and shows the commit it was built from.

If either check fails, delete the zip and report it.

## How releases are built

- Only the release workflow builds release zips, on GitHub's runners, from a
  pushed version tag. No zip is built or uploaded by hand.
- The workflow checks that the tag matches `Cargo.toml`, runs the tests,
  builds without the test harness, and packages the exe with the pinned
  `pdfium.dll` (checked by SHA-256 at build time and again by the app before
  loading it).
- Third-party actions are pinned to a commit, not a tag.
- Release candidates (`-rcN`) are pre-releases and never become the latest
  release.

## If IVRed is signed later

A certificate would be held only by the maintainer, used only by the release
workflow, and only for files that workflow built. Attestations and checksums
would stay.
