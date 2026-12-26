# Build on Omarchy / Arch Linux

The main branch contains the primary GPUI desktop and its
independent Rust backend. The instructions target x86_64 Omarchy. The Linux release build, backend checks and focused credential/MCP/mail tests
have been verified on this box. Desktop feature runtime validation remains
partial; real Google sign-in still requires verification.

## Monarchy theme

Enable **Settings → Appearance → App theme → Monarchy** to inherit Omarchy's
full palette: backgrounds, text, selections, menus, controls, editor/syntax and
status colours, plus native terminal ANSI colours. Light/dark mode follows the
Omarchy palette. Changes are detected automatically within about two seconds,
even if the accent colour stays the same.

If Omarchy is unavailable or its core palette is invalid, Monarchy falls back to
the main Monitter theme, including the terminal. Your chosen light/dark palettes,
custom accent, tint and terminal theme are retained and restored when Monarchy
is turned off. Use **Settings → Appearance → Contrast** to adjust text and
surface contrast. The slider saves when released. It works with Monarchy and
Monitter palettes. Window material, transparency, fonts and layout
remain independent.

Monarchy reads colour literals from Omarchy's current palette; it does not run
theme scripts or alter Omarchy/Hyprland configuration. Websites and applications
running inside a terminal still control their own explicitly specified colours.

**Settings → Appearance → Control corner radius** sets the radius to 0–10
design pixels for panes, chat bubbles, buttons, tabs, and other native controls
across desktop themes. Joined chat bubbles still meet at square edges. The
value scales with the interface. Reset restores the default corners. Monitter
stores this override
in `control-radius.json` in the native profile. The `controlRadius` key accepts
an integer from 0 to 10 or `null` to follow the theme on launch.

## Omarchy accent

In **Settings → Appearance → Accent source**, choose **Omarchy** to use the
current theme's highlight colour for active panes and controls. Theme changes
are picked up automatically within about two seconds. Monitter reads the theme
palette without changing Omarchy or Hyprland configuration. A gradient uses its
first valid colour. If the palette is unavailable, the configured app accent is
used until the theme returns. The choice is saved on this device; **Manual**
restores the configured app accent.

## Dependencies

Install the build tools and the GTK/WebKit dependencies required by the existing
Rust backend and webview crates. Omarchy already supplies a Wayland compositor;
retain its existing GPU driver configuration.

```sh
sudo pacman -S --needed base-devel clang cmake pkgconf git nodejs npm \
  gtk3 webkit2gtk-4.1 libappindicator qt6-base qt6-webengine fontconfig freetype2 openssl \
  libxkbcommon-x11 libx11 libxcb wayland vulkan-headers vulkan-icd-loader
```

Rust 1.95 or newer is required; this source has been checked with Rust 1.98.1.
Use your existing Rust installation if it meets that minimum. With an existing
rustup installation, select the tested version in the checkout:

```sh
rustup toolchain install 1.98.1
rustup override set 1.98.1
```

## Clone, build and run

```sh
git clone --branch main --single-branch \
  https://github.com/soyrex/monitter.git monitter-gpui
cd monitter-gpui
npm ci
npm run build
npm run build:gpui -- --jobs 2
npm run dev:gpui -- --jobs 2
```

Run the optional rustup commands above after entering `monitter-gpui`, before
building. The web build supplies assets required by the shared backend's Tauri
context. The GUI itself is native GPUI. Two compiler jobs limit peak memory use
on the laptop; use `--jobs 1` if the first compile exhausts memory. Keep at least
10 GiB free for a cold build, with additional room for downloaded dependencies.

Debug executables are `.cargo-target/gpui/debug/monitter-gpui-desktop` and
`.cargo-target/gpui/debug/monitter-gpui-server`. The GUI starts its sibling backend
when needed. Closing the GUI leaves that backend running. To run the backend in a
terminal for diagnostics, start it before the GUI:

```sh
.cargo-target/gpui/debug/monitter-gpui-server
```

The build also produces `monitter-mcp` next to the desktop and server binaries.
The persistent server reads the owner's External MCP settings from its profile.

Ctrl+C gracefully shuts down that foreground server. `dev:gpui` writes GUI output
under `artifacts/gpui/debug/preview.stdout.log` and `preview.stderr.log`. For a
foreground GUI run, execute `.cargo-target/gpui/debug/monitter-gpui-desktop` directly.

## Connect a remote MCP client to selected tasks

The VM runs `monitter-mcp` as a stdio MCP server for its client. The bridge
and laptop connect outbound to Monitter’s existing opaque WebSocket relay.
The laptop authenticates the paired device and bearer token on each request.

1. Use a Linux GUI and server built with the **Selected tasks in one project**
   scope. Installing the build and replacing a running backend requires the
   owner's authorization. On the VM, use a bridge built for its CPU and OS.
2. On the laptop, open **Settings → Extensions → External MCP Server**. Set
   the direct WebSocket port to **0** before enabling **External MCP** and
   **Remote rendezvous (E2EE)**. Keep the loopback port nonzero. Refresh
   until the panel shows **Relay connected**. This mode requires only outbound
   HTTPS/WebSocket access to the configured Worker and opens no direct listener.
3. Add an enabled client. Choose **Task runner** and **Selected tasks in one
   project**, then select the project and the existing development tasks.
   Deliver the one-time bearer token to the VM through a private credential
   channel. Supply it to the bridge as `MONITTER_MCP_TOKEN`. Set
   `MONITTER_MCP_CLIENT_ID` to the saved client ID for enrollment and MCP runs.
4. In the VM terminal, run the panel’s **Copy pairing command** with the token
   supplied through the environment. Compare the six-digit verification code
   on both machines, approve that device on the laptop, and confirm the code
   in the terminal. The bridge saves the paired identity in the VM user's
   private state directory.
5. Configure the VM’s MCP client to launch the absolute path to
   `monitter-mcp` with the argument `--remote` and the two environment
   variables above. Leave `MONITTER_MCP_URL` and `MONITTER_MCP_ALLOW_SSH`
   unset for this relay-only connection.
6. Send MCP `initialize`, `notifications/initialized`, then `tools/list`.
   The Task runner grant exposes six tools. List the project and tasks. Check
   that a sibling task outside the grant is rejected. For a positive handoff,
   use a selected running task in a project with build management enabled.
   Its local build queue must already contain a planned request. Read
   `monitter_get_task`, then call `monitter_mark_build_ready` with its
   `task_id`, `build_request_id`, and a fresh `request_id`. Verify the
   ready state in Monitter and the `cloudflare_e2ee_relay` transport in the
   External MCP audit. Repeating the same request ID returns the saved receipt.

For local verification, build the Linux debug binaries, run
`npm ci --prefix relay-cloudflare`, then run
`node scripts/test-scoped-mcp-worker.mjs` from the checkout. The script
builds the Rust fixture and runs the debug bridge against Wrangler's local
runtime with a disposable profile. Set `MONITTER_MCP_FIXTURE_BIN` to
test a bridge from a different package.

## Omarchy tray and restart controls

Linux packages include `monitter-tray`, a small Qt 6 helper beside the backend.
The persistent server starts it automatically in the desktop session. It registers
with Waybar's StatusNotifier tray and remains available after the GUI closes.
Keep the GUI, server, browser helper and tray helper together when installing.
The first supported environment is Omarchy/Hyprland; no Waybar configuration is
changed by the build. Without a tray host or helper, the backend remains usable.

The menu provides Open Monitter, running-agent status, Restart window, Restart
Monitter when agents finish, Restart Monitter now, Cancel pending restart, and
Quit Monitter. Open focuses the existing window through Hyprland or opens the
GUI if closed. Restart window saves and closes the GUI without stopping agents.
Restart Monitter now checks for active turns while pausing admission. An idle backend
restarts immediately. With active agents, the tray asks before interrupting them.
Cancelling or letting the two-minute confirmation expire releases admission.
Full restart uses the backend's existing restart journal; waiting pauses new turns
until current agents finish, while the confirmed immediate option interrupts them
and requests resumption where supported. Quit also requires confirmation.

Restarts and quit require the GUI's private durable-close acknowledgment. If a
window cannot save and close safely, the operation stops with a status error;
the backend is retained. The tray never kills processes by name. Installing a
new build does not restart the live server, so an older server must first be
restarted to activate its tray support.

Isolated verification (no production backend actions):

```sh
QT_QPA_PLATFORM=offscreen .cargo-target/gpui/release/monitter-tray --smoke-test
python3 desktop-gpui/native-tray/smoke.py .cargo-target/gpui/release/monitter-tray
python3 desktop-gpui/native-tray/owner_smoke.py .cargo-target/gpui/release/monitter-gpui-server
python3 desktop-gpui/native-tray/gui_close_smoke.py .cargo-target/gpui/release/monitter-gpui-server .cargo-target/gpui/release/monitter-gpui-desktop
```

The D-Bus smoke requires a running session tray and Python GObject bindings;
the owner smoke uses a temporary profile/install and compiles a tiny test GUI
with `cc`. Qt's tray integration uses the [StatusNotifierItem protocol](https://doc.qt.io/qt-6/qsystemtrayicon.html).

## Wayland rendering

GPUI chooses Wayland when `WAYLAND_DISPLAY` is set, which is normal on Omarchy.
If a renderer/window issue requires trying XWayland, preserve `DISPLAY` and run:

```sh
env -u WAYLAND_DISPLAY -u ZED_HEADLESS \
  .cargo-target/gpui/debug/monitter-gpui-desktop
```

The embedded browser uses an offscreen Qt WebEngine helper on Linux. GPUI stays
on native Wayland; XWayland is not required for browser panes. Native microphone
capture still reports unsupported outside macOS. Hyprland wallpaper sampling
and several macOS-native visual effects also remain unavailable. CLI harnesses and
their authentication must be available locally on this Linux machine; no Mac
credentials, sessions or application profile are copied by these instructions.

Dependency references: [Omarchy manual](https://omarchy.org/manual/),
[Wry 0.55.1 Linux requirements](https://docs.rs/wry/0.55.1/wry/#linux),
[Arch WebKitGTK](https://archlinux.org/packages/extra/x86_64/webkit2gtk-4.1/),
[Arch AppIndicator](https://archlinux.org/packages/extra/x86_64/libappindicator/).

## Environment & Secrets

Environment & Secrets uses the desktop's Secret Service over the user session
D-Bus via native libsecret. On Omarchy/Arch, the required packages are
`gnome-keyring` and `libsecret` (both already installed on this box).
The build and runtime require the libsecret shared library. Other
unlocked Secret Service providers are compatible. Run Monitter in the logged-in desktop session with its session bus
available, and unlock the default keyring if prompted. A headless session must
provide its own session bus and unlocked Secret Service collection.

The vault remains in the system secret store. Monitter never falls back to a
plaintext file if the service is missing or locked. Errors in Settings explain
how to restore access. Changes apply to newly launched local agents.

## LAN access

`npm run build` and Linux `build:gpui` publish the web client into
`$XDG_DATA_HOME/com.monitter.gpui.experimental/lan-web` (default
`~/.local/share/com.monitter.gpui.experimental/lan-web`). An explicit
`MONITTER_GPUI_PROFILE_DIR` takes precedence. To publish an existing web build,
run `npm run publish:lan`, then retry Start in LAN settings. If the cached web
build lacks the Activity Dashboard marker, desktop packaging skips publication
and leaves the current client in place. Run `npm run build` to refresh it.

The backend discovers active private IPv4 and IPv6 interfaces directly on Linux,
including Tailscale. Open a displayed address from a device on the same LAN or
tailnet. When the local Tailscale daemon is running, its verified MagicDNS FQDN is
also advertised and accepted; only this machine's exact name is trusted. HTTP
uses port 19436; HTTPS uses 19437 and the installation's existing local CA, with
IP and MagicDNS SANs. HTTPS still requires trusting that CA on the client.
IPv6 URLs use brackets. Stop and start LAN access to refresh addresses after
joining or changing a tailnet. Access codes and same-origin checks still apply.
The host firewall and tailnet policy must permit the chosen port. The build does
not change firewall rules, Tailscale ACLs, Serve, or Funnel configuration.

## Touchpad momentum

On Wayland, native variable-height lists (including chat history and the agent
sidebar) coast briefly after a touchpad gesture ends. Scrolling remains direct
while fingers are down. A new gesture, click, key press, programmatic jump, or
list boundary stops the coast. Reduced-motion preferences disable it. No
animation frames are scheduled once scrolling settles. Mouse wheels and the
macOS native momentum path retain their existing behavior.

With pointer-gesture hold support (version 3), placing fingers back on the pad
cancels the coast without requiring movement. Lifting them again does not
restart it. Cancellation happens as soon as the compositor reports the hold.

## Alpha fades

Chat viewport edges use GPU alpha masks on Linux, matching the fade into the
translucent background on macOS. The mask covers text, images, and vector paths
and stays anchored to the viewport through nested clipping and scrolling.
Faded regions bypass scroll-tile caching so cached content cannot retain an old
fade position; list virtualization and ordinary retained views remain active.

## Secondary sidebar

The inset task sidebar uses icon selectors with tooltips and follows the interface
font size. Both layouts use GPU backdrop blur with sharp controls and a subtle
border. The side-by-side surface is 75% opaque; in narrow panes it slides over
the chat with an 80% opaque background.

## Process metrics

CPU and RAM metrics use Linux `/proc` for the backend and its descendants,
including CLI/ACP agents. The desktop adds its independent GUI process to local
sidebar and process-dialog totals. CPU includes reaped child time; RAM and rows
exclude zombies. RSS is a best-effort sum and can include shared pages in more
than one process. The sampler requires a mounted, readable `/proc` filesystem.

## MCP servers and Gmail

MCP servers and managed skills use the private local settings store on Linux.
Add or import servers in Settings → MCP servers, skills and plugins, then assign
them to the agents that should have access. A server with no assigned agents
is unavailable to every agent. Changes apply to the next harness launch. Local
Codex, Claude and compatible ACP harnesses support managed MCP servers; SSH and
the legacy OpenCode adapter currently reject them explicitly. Stdio commands
must exist on this box: use a Linux executable from PATH or an absolute Linux
path, and replace any paths imported from a Mac. HTTP servers require a reachable
HTTP(S) endpoint and the configured authentication headers.

Gmail stores its OAuth configuration and account tokens in a separate Secret
Service item using the same libsecret/session requirements as Environment &
Secrets above. Configure your Google desktop OAuth app in Mail accounts, then
press Connect to sign in using the system browser. A working default browser
opener and `curl` are required. The loopback OAuth callback runs locally; no
Mac credentials are copied and no plaintext credential fallback is used. After
sign-in, explicitly assign the account to the agents that should access it.
Real Google authorization must still be verified with the user's account.

## In-app browser

Linux builds compile `desktop-gpui/native-browser/` with `qmake6` and `make` and
place `monitter-native-browser` beside the GUI executable. Keep both files together.
Qt WebEngine and its normal distro runtime resources must be installed; the helper
uses the installed Chromium sandbox and does not disable it. Do not run it as root.
`MONITTER_NATIVE_BROWSER_HELPER` may override the helper path for development.

The helper clears its own inherited `DISPLAY` before initializing Qt; otherwise
Qt may select a broken offscreen GLX path and return grey frames. The parent
desktop keeps its normal display environment.

The helper renders web pages offscreen and GPUI displays their pixels inside the
pane. This preserves native Wayland, GPUI clipping and overlays, and the existing
address composer. HTTP(S), approved local HTML pages and sibling assets, back and
forward navigation, reload, mouse, wheel, committed Unicode text and host clipboard
editing are supported. Ctrl+L opens the address composer; Ctrl+R reloads;
Alt+Left/Right navigates history. Browser tabs share an isolated Qt profile under
`<Monitter profile>/browser-qt/`, separate from the app renderer and system browser.
Saved workspace tabs still restore unloaded. No host IPC is exposed to web pages.

This initial bridge copies frames through CPU memory and limits capture to 30 fps;
it is not a zero-copy GPU integration. Hidden panes stop frame capture. IME preedit
and caret geometry are approximate. HTTP authentication uses an in-pane sign-in
form with a masked password, keyboard navigation and cancellation on hide, close
or navigation. Credentials are held in the helper/browser session, never saved to
disk or added to browser metadata, URLs or page JavaScript. Proxy authentication
is rejected. File chooser, downloads, JavaScript dialogs, permission requests and
new-window popups are rejected. Media permissions, drag-and-drop and accessibility
bridging remain unimplemented. Use the system browser for these workflows.

### Bitwarden

With a page open, hover at the top of the browser pane and click the key icon,
or focus the page and press **Ctrl+Shift+Y**. Choose **Enable Bitwarden** and sign
in inside the pane. **Escape** or **Close** returns to the page. **Disable**
turns off the extension for this Monitter profile, retaining its local data.
After enabling, reload an already open page to let the extension attach its
content scripts.

This integration supports Bitwarden in Google Chrome’s Default profile. Install
the extension in Chrome first. The helper looks for its Manifest V3 package
under `$XDG_CONFIG_HOME/google-chrome/Default/Extensions` (normally
`~/.config/google-chrome/Default/Extensions`). It checks the ID derived from
the manifest’s public key and trusts the local Chrome installation for package
integrity. On each browser helper start it takes a temporary copy of the latest
installed extension code. Chrome cookies, extension storage and vault sessions
stay separate. Bitwarden has permission to read and modify browser pages in
Monitter once enabled. Its popup is a separate extension page, excluded from
tab metadata, page evaluation and saved snapshots.

The helper uses the Omaweb Qt WebEngine at `/usr/lib/omaweb/lib` when available
at build time. Bitwarden needs its active-tab API (`setSelectedPage`). A stock
Qt build still supports ordinary browsing. Use `CONFIG+=stock_webengine` with
qmake to opt out of the private engine. Other extensions, extension pop-out
windows and sign-in flows requiring external windows are unsupported.

The helper smoke test uses temporary profiles and tests real rendering, HiDPI,
input, clipboard, multiple views, URL policy and history without connecting to the
Monitter backend:

```sh
python3 desktop-gpui/native-browser/smoke.py \
  .cargo-target/gpui/debug/monitter-native-browser
python3 desktop-gpui/native-browser/auth_smoke.py \
  .cargo-target/gpui/debug/monitter-native-browser
python3 -B desktop-gpui/native-browser/load_smoke.py \
  .cargo-target/gpui/debug/monitter-native-browser
# Requires the Omaweb engine and Chrome’s Bitwarden package for its public ID.
python3 -B desktop-gpui/native-browser/bitwarden_smoke.py \
  .cargo-target/gpui/debug/monitter-native-browser
```

For an isolated native desktop rendering check, build with `--visual-export`, then
set `MONITTER_GPUI_HTML_SMOKE_FILE` to an absolute local HTML path and
`MONITTER_GPUI_PROFILE_DIR` to a fresh absolute temporary directory. The GUI loads the page, logs a `MONITTER_HTML_SMOKE_RESULT` JSON
result, and exits without starting the backend. The pinned Linux GPUI renderer
does not support `render_to_image`; use a compositor screenshot for visual
verification.

## Mac workspace shortcuts on Omarchy

The Linux GUI accepts the Mac workspace shortcuts with Super in place of Command
and Alt in place of Option. On Omarchy, plain Super+arrows focus adjacent panes
in all four directions, matching the desktop window-navigation convention. At
the edge of the internal layout, focus passes to Omarchy in the same direction. The existing Linux Ctrl shortcuts remain available.
Super+W closes the focused pane, including a terminal, and leaves the window open
after the final pane closes. Super+Q keeps Omarchy's whole-window close.
Primary and detached workspace windows expose the Wayland app ID
`com.monitter.gpui.experimental`.

Omarchy consumes several of these chords before applications see them. The
optional [shortcut router](omarchy/monitter-shortcuts.lua) forwards the supported
global app commands to Monitter while it is focused, including split/tab commands,
pane navigation and Monitter workspace selection. Unmapped chords retain their
original Omarchy callbacks and options. Super+Enter is explicitly reserved for
Omarchy's terminal launcher; Super+L has no global Monitter command and keeps
changing the Omarchy layout. Context-only browser shortcuts are not captured
globally. Other applications retain all their original compositor bindings.
Previously unbound chords continue to reach other applications.

To install, back up `~/.config/hypr/hyprland.lua` and `bindings.lua`, then copy the
router to `~/.config/hypr/monitter-shortcuts.lua`. In `hyprland.lua`, immediately
before loading `default.hypr.omarchy`, add:

```lua
require("hypr.monitter-shortcuts")
```

Immediately after loading your personal `hypr.bindings`, add:

```lua
require("hypr.monitter-shortcuts").install_missing()
```

Remove an older standalone Monitter Super+W override from `bindings.lua`; the
router now handles it. Run `hyprctl reload` and `hyprctl configerrors` and resolve
any configuration errors. The updated GUI must be built and relaunched; reloading
Hyprland alone does not activate new application actions.

The Mac workspace bindings include:

| Shortcut on Omarchy | Monitter action |
| --- | --- |
| Super+D / Super+Shift+D | Split vertically / horizontally |
| Super+T / Super+W | Open tab / close focused pane |
| Super+arrows | Focus adjacent pane; at an edge, focus the next Omarchy window |
| Ctrl+Up / Ctrl+Down | Zoom pane / restore layout |
| Super+Ctrl+arrows | Move the focused tab toward another pane |
| Super+Alt+Up / Down | Focus the pane above / below |
| Super+Alt+Left / Right | Previous / next tab |
| Super+Shift+arrows or Super+[ / ] | Previous / next workspace |
| Super+1–9 | Select workspace |
| Super+K / Super+P | Switcher / commands |
| Super+, | Preferences |

This maps Monitter's application commands; macOS system gestures and OS-reserved
shortcuts are outside the router. Clipboard shortcuts retain Omarchy's universal
clipboard handling.

Validate the router without touching the compositor:

```sh
lua desktop-gpui/omarchy/shortcuts_test.lua
```

For an optional local Apple GPU Laya SystemOne service, see the [offline MLX adapter instructions](../scripts/laya-mlx/README.md).
