# The macOS release

The macOS package is signed and notarized in CI, on a GitHub-hosted Mac. No person's Mac holds the certificates. The job is written and has not run: it needs the secrets below first.

## What you set up, once

Do these on your Apple Developer account and in the repository settings. Put no value in the repo, a log, a settings file or a chat (ground rule 2).

1. Make two certificates for 626Labs LLC: **Developer ID Application** and **Developer ID Installer**.
2. Export each one from Keychain Access as a `.p12`, with its private key. Use one password for both.
3. Make an App Store Connect API key with access to the notary service. Keep the `.p8` file, the key id and the issuer id.
4. In the repository settings, open the environment **release**. It allows only `main` and `v*` tags. Add these secrets:

| Secret | What it holds |
|---|---|
| `APPLE_APP_CERT_P12_BASE64` | The Developer ID Application `.p12`, as base64 on one line |
| `APPLE_INSTALLER_CERT_P12_BASE64` | The Developer ID Installer `.p12`, as base64 on one line |
| `APPLE_CERT_PASSWORD` | The password of both `.p12` files |
| `APPLE_NOTARY_KEY_P8_BASE64` | The `.p8` file, as base64 on one line |
| `APPLE_NOTARY_KEY_ID` | The key id |
| `APPLE_NOTARY_ISSUER_ID` | The issuer id |

5. In the same environment, add the variable `APPLE_TEAM_ID`: the 10 characters of your team id. It is not a secret. The job stops if a certificate names another team.

`base64 -i <file> | tr -d '\n' | pbcopy` puts a file on the clipboard as one line of base64. Paste it into the secret, then clear the clipboard.

## The dry run

Run this before the first tag. It makes no tag and no release.

1. Open **Actions**, choose **Release (macOS dry run)**, and run it from `main`.
2. The job builds, signs, notarizes, staples and checks. It takes about 20 minutes. Most of that is Apple's notary service.
3. A green run keeps the files as the artifact `mac-release-dry-run` for 7 days.
4. Download the artifact and open the `.pkg` on a Mac. It should install with no Gatekeeper warning.

The first run is the first test of every signing step. Read "Not yet proved" below before you trust it.

## A release

1. Set the repository variable `MAC_RELEASE` to `on`. Without it the macOS job does not run, and a tag makes the Windows release only.
2. Push the tag `vX.Y.Z`, as for Windows. The tag must equal the version in `apps/agent/Cargo.toml`.
3. The Windows job makes the draft GitHub Release. The macOS job then adds the `.pkg`, the portable zip, the full package and `releases.osx.json`.
4. Review the draft and publish it by hand.

Do not publish a draft that has no macOS files, if a Mac build of an earlier version is in use. Those Macs find no update until the next release.

## What the job checks

Each check stops the job.

- The keychain holds one Developer ID Application identity and one Developer ID Installer identity, both of `APPLE_TEAM_ID`.
- The packed app passes `codesign --verify --deep --strict`.
- The app, the Agent inside it, the update helper and both programs are signed by that identity, under the hardened runtime, with Apple's time stamp.
- No signature holds an entitlement.
- The Terminal and the Agent each answer `--pipe-trust` with "pipe trust: xpc, team" and `APPLE_TEAM_ID`. A release never has the Unix socket.
- Both programs print the same two rules that the pipe holds its peers to. `codesign` says that the signed Agent meets the Agent's rule and the signed Terminal the Terminal's. Neither meets the other's rule, and the update helper meets neither.
- Gatekeeper accepts the app and the `.pkg` as "Notarized Developer ID".
- The app and the `.pkg` hold a stapled ticket.
- The `.pkg` is signed by the installer identity.
- No release program holds a smoke word or a loopback address (`scripts/build-mac.sh`).

## How it signs

- `scripts/build-mac.sh` signs inside out: the Agent's helper app first, then the app that holds it.
- `vpk pack` adds its update helper and two version files, so the outer app must be signed again at pack time. `--signDisableDeep` makes vpk sign only what it adds and the outer app. The Agent keeps the signature from the build.
- vpk signs the `.pkg`, sends the app and the `.pkg` to the notary service, and staples the answers.
- The certificates live in a keychain in the runner's temporary folder. The script removes it at the end, and the job removes it once more.

## Not yet proved

No signed run has happened. These are open until the first dry run:

- That `--signDisableDeep` with the helper app inside gives a bundle that passes every check. The flag and its meaning come from the vpk program's own text.
- That vpk staples the app before it makes the zip. If not, the stapled-ticket check on the app fails and the job stops.
- That the runner has the .NET that vpk 1.2.161 needs. `DOTNET_ROLL_FORWARD=Major` lets a newer one run it.
- Apple silicon only: the runner builds for its own processor. A Mac with an Intel processor cannot run this build.
- An update between two signed versions, and the admin question for an app in `/Applications`.
- A machine key that an ad hoc build stored in the Keychain. Expect the signed build to ask for it, or to need a new enrollment.
- The pipe of a signed build. The Terminal and the Agent of a release talk over XPC, and each holds the other to a Developer ID certificate of the team. `scripts/pipe-check-mac.sh` proved the transport with ad hoc signatures, and proved that the release's rule refuses a program with no certificate. No program with a certificate has met the rule. The dry run is the first test: the job asks `codesign` whether each signed program meets its rule, and stops if not. No signed Terminal has yet connected to a signed Agent. After the first install, open a Terminal window and read `~/.626labs/agent/logs/agent.log`: it must hold "terminal connected". If it does not, the Terminal shows no Agent, and no approval reaches it.
- The rendezvous job. The Agent puts a launchd job on at its start (`dev.626labs.agent.pipe`, from `~/.626labs/agent/pipe-rendezvous.plist`). Not yet seen with a notarized app in `/Applications`: that launchd takes the job, and that macOS shows no "background item" notice for it.

## If a release is bad

A draft is not public. Delete the draft and the tag, fix, and tag again with a new version.

After publishing: publish a new version. Do not delete a published release that Macs have installed, because the feed `releases.osx.json` is how they find the next one.
