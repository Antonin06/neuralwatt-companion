# Neuralwatt Companion

[Français](README.fr.md)

A macOS menu bar app that shows whether you are using your monthly [Neuralwatt](https://neuralwatt.com) quota too fast.

> Unofficial app. It is not affiliated with, or endorsed by, Neuralwatt.

![The app in light and dark mode](docs/screenshot-en.png)

## What it shows

- **In the menu bar:** the share of your monthly quota already used, with a ▲ when you are ahead of the calendar.
- **Monthly quota:** a meter with one cell per day and a marker for today, the date your quota would run out, and how much you can use per day to last until the reset.
- **Free daily energy:** what is left today, when it resets and which models it covers.

The interface is in English or French, depending on your Mac's language.

## Install

Requires macOS 14.5 or later.

### Download

1. Get the `.dmg` from the [latest release](../../releases/latest) and drag the app into Applications.
2. Open it. macOS blocks it the first time, because the app is not notarized by Apple.
3. Go to **System Settings > Privacy & Security**, scroll down and click **Open Anyway**.

You may have to allow it again after an update. If you would rather not, build it yourself: macOS does not block apps built on your own Mac.

To check that GitHub Actions built the `.dmg` from this repository, use the [GitHub CLI](https://cli.github.com):

```bash
gh attestation verify path/to/the-file.dmg --repo Antonin06/neuralwatt-companion
```

### Updates

When a new version is out, the app shows it with an **Update** button. Nothing is downloaded or installed until you click it. The app only accepts updates signed with this project's key. You can also check from the settings.

### Build it yourself

You need [Rust](https://rustup.rs) 1.92 or later, [Node.js](https://nodejs.org) 20 or later and the Xcode command line tools (`xcode-select --install`). Clone this repository, then run:

```bash
npm ci
npm run build
cp -R "src-tauri/target/release/bundle/macos/Neuralwatt Companion.app" /Applications/
```

## Set up

Click the menu bar icon, open the settings and paste an API key from the [Neuralwatt portal](https://portal.neuralwatt.com). The settings then show the name of the key in use.

## Privacy

- Your API key is stored in the macOS keychain, never in a file. The app accesses it with Apple's `security` tool, so that macOS does not ask for your password after each update. The trade-off is that other programs running under your account can read it with that tool too.
- The app reads your quota from `api.neuralwatt.com`, once a minute and when you open it. It sends no prompts and has no analytics.
- It also asks GitHub whether a new version exists, when it starts and then once a day. Like any website you visit, GitHub sees your IP address. Your key and your usage are never sent there.

## How the pace is computed

The app compares the share of the quota used with the share of the cycle elapsed, and turns the gap into days. Under one day, you are on pace. The projection extends your average usage since the start of the cycle, and only appears after two days.

On yearly plans and trials, Neuralwatt resets the quota every 30 days. The app counts these cycles from the start of the current billing period.

## Development

```bash
npm run dev    # run the app
npm test       # run the tests
```

To release, update the version in `src-tauri/Cargo.toml`, then push a matching tag such as `v0.1.0`. GitHub Actions builds the `.dmg` and the signed update, and creates a draft release. Installed apps offer the new version once you publish that draft.

Updates are signed with a private key stored in the `release` environment of the repository (`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). Keep an offline copy: without it, installed apps can no longer be updated.

## License

[MIT](LICENSE)
