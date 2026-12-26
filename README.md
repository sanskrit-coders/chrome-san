# chrome-san

Chrome Manifest V3 extension + Rust Native Messaging host (`chrome-san-host`) to select text on any web page, right-click **"Save to my notes"**, and invoke a designated AI (OpenCode by default) with:

> `Save as a hugo site page linking to the source`

## How it works

1. **Extension (`extension/`)**:
   - Registers two selection context menu items: **"Save to my notes"** (starts a new AI session) and **"Save to my notes (reuse session)"** (reuses the last `chrome-san` session for the working directory).
   - Uses `activeTab` + `chrome.scripting.executeScript` to capture the full selection (preserving line breaks), selection HTML with resolved absolute links/images, page title, URL, canonical URL, language, meta tags (`author`, `site_name`, `published_time`, `description`), and the Chrome profile account email (`chrome.identity.getProfileUserInfo`, e.g. `vvasuki`).
   - Falls back cleanly to `info.selectionText` / `tab.url` on restricted pages (such as Chrome's built-in PDF viewer).
   - Sends the payload via Chrome Native Messaging (`org.sanskrit_coders.chrome_san`) to `chrome-san-host`.
   - Toolbar popup (`popup.html`) shows host status, recent dispatches with session IDs and retry buttons, and quick-save buttons; Settings (`options.html`) lets you customize the prompt, AI backend, working directory, model, agent, custom command, skill, and notifications.

2. **Native Messaging Host (`host/`, Rust)**:
   - Compiled to `~/.cargo/bin/chrome-san-host`.
   - Default backend (`opencode`): ensures the OpenCode background service is running, creates a new OpenCode session in the configured working directory (`/home/vvasuki/gitland` by default), posts the prompt + captured web context via `opencode api`, optionally triggers `notify-send`, and spawns a bounded detached completion watcher (`--wait`) that notifies when OpenCode finishes.
   - Custom backend (`custom`): writes prompt & payload JSON to `/tmp/opencode/` and invokes any custom CLI command (receiving the prompt on stdin plus `CHROME_SAN_*` environment variables), so you can swap the designated AI later without changing the extension.

## Installation

Run `./install.sh` (builds `chrome-san-host`, installs it to `~/.cargo/bin/chrome-san-host`, and registers `~/.config/google-chrome/NativeMessagingHosts/org.sanskrit_coders.chrome_san.json`):

```sh
./install.sh
```

Then load the extension into your target Chrome profile (for example, `vvasuki` / `Default` or `Profile 1`):

1. Open `chrome://extensions` in that Chrome profile.
2. Enable **Developer mode** (top right).
3. Click **Load unpacked** and choose `<repo>/extension`.
4. Confirm the extension ID is `lidpadhohogmfnedefpofgcmbjblpkjj` (deterministic via `manifest.json`'s `"key"`).

## Configuration

Settings can be edited in the extension's **Settings** page (`options.html`), or globally on disk in `~/.config/chrome-san/config.json`:

```json
{
  "backend": "opencode",
  "working_dir": "/home/vvasuki/gitland",
  "default_prompt": "Save as a hugo site page linking to the source",
  "model": "",
  "agent": "build",
  "custom_command": "",
  "skill": "url-note-saving",
  "extra_instructions": "",
  "notify_on_start": true,
  "notify_on_complete": true,
  "show_in_session_list": true,
  "reuse_session_id": "",
  "wait_timeout_secs": 900
}
```

## Chrome Web Store packaging

Chrome Web Store rejects uploads containing the unpacked `"key"` field in `manifest.json`. Build a store-ready archive with:

```sh
./package_cws.sh
```

This outputs `dist/chrome-san-cws.zip` with `"key"` stripped from `manifest.json`. Once published, add the Chrome Web Store extension ID to `allowed_origins` in `install.sh` / `~/.config/google-chrome/NativeMessagingHosts/org.sanskrit_coders.chrome_san.json`.

## Testing

```sh
cargo test --manifest-path host/Cargo.toml
~/.cargo/bin/chrome-san-host --ping
```
