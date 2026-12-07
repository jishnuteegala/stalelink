# Publishing operations

This guide records the external account configuration and credential maintenance
that cannot be inferred from the repository. It contains no secret values and is
safe to keep under version control.

## Current channels

| Channel | Credential | External state |
| --- | --- | --- |
| GitHub Releases | `GITHUB_TOKEN` | `v0.1.0` is published with all assets. |
| npm | Trusted publishing (OIDC), no stored secret | `@jishnuteegala/stalelink` is published at `0.1.0` with provenance; the `0.0.0` bootstrap placeholder remains under the `bootstrap` tag. |
| Homebrew and Scoop | `PACKAGES_GITHUB_TOKEN` | The Homebrew formula is live in `jishnuteegala/homebrew-tap`. The Scoop manifest was pushed to the bucket root instead of `bucket/`, so `scoop install` cannot see it. The publish step now writes `bucket/stalelink.json` and deletes the root file; rerun **Publish Scoop manifest** with tag `v0.1.0` to move it. |
| WinGet | `WINGET_GITHUB_TOKEN` | `jishnuteegala.stalelink` is not in `microsoft/winget-pkgs`. The first manifest needs an interactive `komac new` submission or a manual manifest PR to `microsoft/winget-pkgs`; the workflow only submits updates for existing packages. |
| AUR | `AUR_KEY` | `stalelink-bin` is not published. The first push attempt hit AUR maintenance downtime; rerun **Publish AUR package** with tag `v0.1.0` to retry. |
| Chocolatey | `CHOCOLATEY_API_KEY` | `stalelink` `0.1.0` is approved and live on community.chocolatey.org. |
| crates.io | `CARGO_REGISTRY_TOKEN` | `stalelink-core` and `stalelink` are published at `0.1.0`. |

## npm trusted publishing

npm trusted publishing exchanges GitHub's short-lived OIDC identity for a
single-use publish credential. It requires Node 22.14 or newer, npm 11.5.1 or
newer, a GitHub-hosted runner, and `id-token: write`. The publish job already
uses Node 24, npm 12, and the required permission.

The steps below record the one-time bootstrap, kept for reference if the package ever needs to be re-created.
It was completed for `v0.1.0`; the provenance check below still applies to each release.

Bootstrap the sole cargo-dist npm package before merging the first release PR:

```sh
gh api repos/jishnuteegala/.github/contents/scripts/npm-oidc-bootstrap.sh --jq .content | base64 -d > npm-oidc-bootstrap.sh
bash npm-oidc-bootstrap.sh all --repo jishnuteegala/stalelink --workflow release.yml @jishnuteegala/stalelink
```

The package is the scoped `@jishnuteegala/stalelink`: npm rejects the unscoped
name as too similar to the existing `stylelint` package (E403).

The central script publishes a `0.0.0` placeholder under the `bootstrap` tag,
configures trusted publishing, locks publishing to 2FA, and verifies the result.
Its `publish` and `lock` phases prompt for web-based EOTP, so run them
interactively. An agent may run its `trust` and `verify` phases without an OTP.

Configure one npm trusted publisher:

| Field | Value |
| --- | --- |
| Organization or user | `jishnuteegala` |
| Repository | `stalelink` |
| Workflow filename | `release.yml` |
| Environment | Leave empty |
| Allowed actions | `npm publish` |

Use `release.yml`, not `publish-npm-oidc.yml`. npm validates the calling
workflow when a reusable workflow performs publishing. `release-plz.yml`
dispatches the top-level `release.yml`; that workflow calls the reusable
`publish-npm-oidc.yml`, so the OIDC claim carries `release.yml` as the calling
workflow. `publish-npm-oidc.yml` cannot be dispatched independently.

The initial bootstrap happens before the first release. Merge the release PR
after it completes; the real `0.1.0` release then publishes with OIDC and npm
provenance. npm publishes after the GitHub Release is public, so an npm
failure never holds the release in draft. The job tolerates npm E404 only as a
recovery fallback: it stays green and writes a warning to the job summary.
Bootstrap before the first release rather than relying on this fallback.

Set publishing access to require 2FA and disallow tokens; OIDC trusted
publishing is unaffected:

```sh
npm access set mfa=publish @jishnuteegala/stalelink
```

After every release, verify npm provenance:

```sh
version=0.1.0
npm view "@jishnuteegala/stalelink@$version" --json dist.attestations \
  | node -e 'const a=JSON.parse(require("fs").readFileSync(0,"utf8"));process.exit(a&&a.provenance?0:1)' \
  && echo 'stalelink: provenance OK' || echo 'stalelink: NO PROVENANCE'
```

The package page should show npm's "Built and signed on GitHub Actions"
provenance badge linking to this repository.

## Channel credentials

### Homebrew and Scoop

`PACKAGES_GITHUB_TOKEN` is one fine-grained GitHub PAT with access only to
`jishnuteegala/homebrew-tap` and `jishnuteegala/scoop-bucket`. Its repository
permission is **Contents: Read and write**; no account permissions are needed.

### WinGet

`WINGET_GITHUB_TOKEN` writes the version branch to the
`jishnuteegala/winget-pkgs` fork and opens or discovers the upstream Microsoft
PR. Use a fine-grained PAT scoped to the fork with **Contents: Read and write**.
If GitHub rejects upstream PR operations with that token, use a classic token
limited to `public_repo`.

### AUR

`AUR_KEY` is an unencrypted, dedicated Ed25519 private key. Its public key must
remain registered in the AUR account. Keep the keypair outside repositories:

```sh
ssh-keygen -t ed25519 -f ~/.ssh/aur_stalelink_ed25519 -N ""
gh secret set AUR_KEY --repo jishnuteegala/stalelink < ~/.ssh/aur_stalelink_ed25519
```

### Chocolatey

`CHOCOLATEY_API_KEY` comes from the Chocolatey account page. The publisher
submits a package whose installer pins the released Windows ZIP URLs to their
SHA256 checksums. A successful push means submitted, not necessarily publicly
installable: validation, scanning, and moderation follow.

### crates.io

`CARGO_REGISTRY_TOKEN` is a crates.io API token with publish authority for
`stalelink-core` and `stalelink`. Create it at
<https://crates.io/settings/tokens/new> with exactly these values:

| Field | Value |
| --- | --- |
| Name | `stalelink-release` |
| Expiration | 90 days (add a rotation reminder; see [rotation](#rotation-and-incident-response)) |
| Scopes | `publish-new` and `publish-update` only (the first release publishes both crates as new; later releases are updates) |
| Crates | The pattern `stalelink*`, not Unrestricted (matches `stalelink-core` and `stalelink`, including before first publication) |

Do not grant `change-owners`, `yank`, or `trusted-publishing`.

## Setting secrets

For single-line credentials, let `gh` prompt so values do not enter shell
history:

```sh
gh secret set PACKAGES_GITHUB_TOKEN --repo jishnuteegala/stalelink
gh secret set WINGET_GITHUB_TOKEN --repo jishnuteegala/stalelink
gh secret set CHOCOLATEY_API_KEY --repo jishnuteegala/stalelink
gh secret set CARGO_REGISTRY_TOKEN --repo jishnuteegala/stalelink
```

List secret names and update times with:

```sh
gh secret list --repo jishnuteegala/stalelink
```

GitHub never reveals stored secret values. A recent update time proves only
that a value was stored, not that it is valid.

## Monitoring

After every release:

1. Confirm the **Release** workflow completed.
2. Confirm GitHub release assets match `sha256.sum`.
3. Confirm `@jishnuteegala/stalelink` exists on npm and its provenance is linked to this repository.
4. Confirm the Homebrew formula and Scoop manifest reference the released version.
5. Confirm the WinGet PR is open or merged and its validation checks pass.
6. Confirm the AUR package version, source checksum, and `git` dependency.
7. Confirm Chocolatey is approved and its verifier/scan results pass.
8. Confirm `stalelink-core` and `stalelink` appear at the expected crates.io versions.

Before announce, the **Release** workflow checks that every planned artifact
exists, that `sha256.sum` lists every archive and matches, and that each
native binary reports the release version. Prereleases skip this check, like
every publish job. The nFPM Linux packages are also built before announce and
uploaded to the draft, because an immutable release accepts no new assets
once it is published. If either fails, the release stays in draft; after a
transient failure, re-run the failed jobs of that Release run
(`gh run rerun <run-id> --failed`) to finish the same draft. Every other
package channel runs after the GitHub Release is public.

If `announce` fails after it started uploading, the release is still a draft, but re-running the failed jobs then stops with "asset under the same name already exists".
The upload step in `release.yml` does not replace existing assets, and that file is generated by cargo-dist, so it is not edited by hand.
Before re-running, delete the assets that `announce` uploaded from the draft and keep the nFPM packages, because the re-run does not rebuild them:

```sh
tag=v0.2.0
run_id=12345678901
gh release view "$tag" --repo jishnuteegala/stalelink --json isDraft,assets \
  --jq 'select(.isDraft) | .assets[].name' \
  | grep -Ev '\.(deb|rpm|apk|pkg\.tar\.zst)$|-linux-packages\.sha256$' \
  | while read -r asset; do gh release delete-asset "$tag" "$asset" --repo jishnuteegala/stalelink --yes; done
gh run rerun "$run_id" --failed
```

The `select(.isDraft)` filter makes the first command delete nothing once the release is published.

A release that fails after tagging is fixed on `main` and shipped as the next
patch version. Do not re-dispatch the **Release** workflow from `main` for an
existing tag: that builds a different commit than the tag points to. The
failed tag stays, because the `v*` tag ruleset blocks deleting it; delete its
leftover draft release so only shipped versions remain.

A single package channel that fails after the GitHub Release is public can be
re-run on its own. Use **Actions -> Publish ... -> Run workflow** with the tag
for Homebrew, Scoop, AUR, WinGet and Chocolatey. npm has no dispatch entry,
because its trusted publisher is bound to `release.yml`. To retry npm, re-run
only its job in the Release run within GitHub's 30-day re-run window: **Re-run
job** on `custom-publish-npm-oidc / publish`, or
`gh run rerun --job <job-id>` with the ID from `gh run view <run-id> --json jobs`.
This also works after an E404 bootstrap fallback, whose job is green.
If the version is already on npm, the job skips `npm publish` and says so in the job summary.
Homebrew, Scoop and AUR commit only when the manifest changed, so re-running one for a version they already have ends green without a commit.
Do not re-run all jobs: the published release cannot take the pre-announce uploads a second time, so the run stops before npm.
Channel dispatches refuse prereleases and drafts.

## Rotation and incident response

Review credentials quarterly and after maintainer, repository, or account
changes. Also monitor provider expiry emails and failed publishing jobs.

| Credential | Normal maintenance | Rotation procedure |
| --- | --- | --- |
| npm trusted publisher | Audit the package configuration quarterly | No secret rotation; update the publisher immediately if repository/workflow identity changes. If OIDC breaks, temporarily allow a short-lived package token only to recover, then restore disallow-tokens and revoke it. |
| `PACKAGES_GITHUB_TOKEN` | Check expiry, selected repositories, and Contents permission quarterly | Create replacement, update secret, prove a write on the next new manifest publication, then revoke old PAT. |
| `WINGET_GITHUB_TOKEN` | Check expiry, fork scope, and Contents permission quarterly | Create replacement, update secret, prove a write on the next new WinGet branch, then revoke old PAT. |
| `AUR_KEY` | Check registered AUR public keys quarterly | Generate a new pair, register its public key, update secret, prove a package update, then remove the old key. |
| `CHOCOLATEY_API_KEY` | Check Chocolatey account and moderation notifications quarterly | Regenerate on Chocolatey, immediately update the GitHub secret, and prove it on the next new submission. |
| `CARGO_REGISTRY_TOKEN` | Check crates.io token ownership and publish scope quarterly | Create replacement, update secret, prove it on the next ordered crates.io publication, then revoke old token. |

If a credential may be exposed, revoke or remove it at the provider first,
rotate it, inspect workflow and provider audit logs, and rerun only after the
new credential is installed. Deleting a GitHub secret alone does not revoke the
credential at its provider.

## Repository controls

- Keep default workflow permissions read-only.
- Keep "Allow GitHub Actions to create and approve pull requests" enabled:
  the bundled switch is what lets `release-plz` open release PRs under the
  built-in `GITHUB_TOKEN`.
- Require maintainer approval before workflows from external forks run.
- Require CI and release checks on `main`.
- Protect immutable `v*` tags and keep repository-level immutable releases on.
- Allow only GitHub-owned actions and explicitly approved third-party actions,
  enforcing full-SHA pinning in repository settings.
- Keep PR CI on `pull_request` with read-only permissions and no secrets.
  Never check out fork code from `pull_request_target` or a privileged
  `workflow_run`.
- Keep CodeQL default setup enabled for Actions, Go, and JavaScript/TypeScript (the languages enabled today).
  Rust may also be selectable in Settings > Code security; the REST language list does not accept `rust`.
- Keep publishing credentials in GitHub Actions secrets, never in this file.
