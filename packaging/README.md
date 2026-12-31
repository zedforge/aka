# Releasing aka

## Cutting a release

1. Update the version in `Cargo.toml` and add a `## x.y.z` section to `CHANGELOG.md`.
2. Commit, then tag and push:
   ```sh
   git tag v0.1.0
   git push origin main v0.1.0
   ```
3. The `Release` workflow builds macOS, Linux and Windows binaries (Intel and ARM each), packages them with checksums, and publishes a GitHub release. Its notes come from the changelog section for that version.

The release includes `install.sh`, `install.ps1` and a `checksums.txt`, so these work straight away:

```sh
curl -fsSL https://github.com/zedforge/aka/releases/latest/download/install.sh | sh
```

```powershell
irm https://github.com/zedforge/aka/releases/latest/download/install.ps1 | iex
```

## Package managers

The Release workflow updates Homebrew and Scoop by itself, then installs aka from both to check they work. To publish a version again, run the `Packages` workflow by hand with that version.

Each repository has a deploy key that can only write to it. The private half is a secret in this repository. To replace one, make a new key with `ssh-keygen -t ed25519`, add the public half to the repository as a deploy key with write access, and update the secret. Delete the private key file afterwards.

| | Repository | Secret | Turned on by the variable |
|---|---|---|---|
| Homebrew | `zedforge/homebrew-tap` | `HOMEBREW_TAP_KEY` | `HOMEBREW_TAP_ENABLED` = `true` |
| Scoop | `zedforge/scoop-bucket` | `SCOOP_BUCKET_KEY` | `SCOOP_BUCKET_ENABLED` = `true` |

People install with:

```sh
brew install zedforge/tap/aka
```

```powershell
scoop bucket add zedforge https://github.com/zedforge/scoop-bucket
scoop install aka
```

### winget

This one is still off. The first version has to go in by hand, since the winget maintainers review new packages:

```powershell
winget install wingetcreate
wingetcreate new https://github.com/zedforge/aka/releases/download/v0.1.0/aka-v0.1.0-x86_64-pc-windows-msvc.zip
```

Use `zedforge.aka` as the package identifier. Once it's accepted, add a classic token with `public_repo` scope as the secret `WINGET_TOKEN` and set the variable `WINGET_ENABLED` = `true`. Later releases are then submitted automatically.

## Checking the packaging locally

`render.sh` prints the Homebrew formula or Scoop manifest for a release:

```sh
packaging/render.sh homebrew 0.1.0
packaging/render.sh scoop 0.1.0
```

Set `AKA_CHECKSUMS` to a local `checksums.txt` to try it without a published release.
