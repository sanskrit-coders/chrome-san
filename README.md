# chrome-san

Chrome Manifest V3 extension + Rust Native Messaging host (`chrome-san-host`) to select text or right-click a link on any web page, pick **"Save to my notes"** (or **"Save to my notes (reuse session)"**), and invoke a designated AI (OpenCode by default) with:

> `Save as a hugo site page linking to the source`

## How it works

1. **Extensions (`extension/` & `extension-reuse/`)**:
   - Because Chrome automatically nests multiple context-menu items from a single extension into a submenu, **chrome-san** splits the two top-level items across two lightweight MV3 extensions sharing the same native host:
     - `extension/` (`chrome-san`): registers **"Save to my notes"** directly at top level (starts a new AI session) plus the toolbar popup & Settings UI.
     - `extension-reuse/` (`chrome-san (reuse session)`): registers **"Save to my notes (reuse session)"** directly at top level (reuses the last `chrome-san` session for the working directory, inheriting settings from `~/.config/chrome-san/config.json`).
   - Uses `activeTab` + `chrome.scripting.executeScript` to capture the full selection (preserving line breaks), selection HTML with resolved absolute links/images, right-clicked target link URL/text (`contexts: ["selection", "link"]`), page title, URL, canonical URL, language, meta tags (`author`, `site_name`, `published_time`, `description`), and the Chrome profile account email (`chrome.identity.getProfileUserInfo`, e.g. `vvasuki`).
   - Falls back cleanly to `info.selectionText` / `tab.url` on restricted pages (such as Chrome's built-in PDF viewer).
   - Sends the payload via Chrome Native Messaging (`org.sanskrit_coders.chrome_san`) to `chrome-san-host`.
   - Toolbar popup (`popup.html`) shows host status, recent dispatches with session IDs and retry buttons, and quick-save buttons; Settings (`options.html`) lets you customize and sync `~/.config/chrome-san/config.json` (prompt, AI backend, working directory, model, agent, custom command, skill, and notifications).

2. **Native Messaging Host (`host/`, Rust)**:
   - Compiled to `~/.cargo/bin/chrome-san-host`.
   - Default backend (`opencode`): ensures the OpenCode background service is running, creates a new OpenCode session in the configured working directory (`/home/vvasuki/gitland` by default), posts the prompt + captured web context via `opencode api`, optionally triggers `notify-send`, and spawns a bounded detached completion watcher (`--wait`) that notifies when OpenCode finishes.
   - Custom backend (`custom`): writes prompt & payload JSON to `/tmp/opencode/` and invokes any custom CLI command (receiving the prompt on stdin plus `CHROME_SAN_*` environment variables), so you can swap the designated AI later without changing the extension.

## Installation

Run `./install.sh` (builds `chrome-san-host`, installs it to `~/.cargo/bin/chrome-san-host`, and registers `~/.config/google-chrome/NativeMessagingHosts/org.sanskrit_coders.chrome_san.json`):

```sh
./install.sh
```

Then load the unpacked extension(s) into your target Chrome profile (for example, `vvasuki` / `Default` or `Profile 1`):

1. Open `chrome://extensions` in that Chrome profile.
2. Enable **Developer mode** (top right).
3. Click **Load unpacked** and choose `<repo>/extension` (ID: `lidpadhohogmfnedefpofgcmbjblpkjj` — adds **Save to my notes**).
4. Click **Load unpacked** and choose `<repo>/extension-reuse` (ID: `mblcdecfdejcjdmjdidlfbboleodogdn` — adds **Save to my notes (reuse session)** directly alongside it, with no submenu).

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

## Testing

```sh
cargo test --manifest-path host/Cargo.toml
~/.cargo/bin/chrome-san-host --ping
```
