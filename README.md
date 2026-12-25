<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="branding/litecord-banner-white.svg">
  <img src="branding/litecord-banner-black.svg" width="420" alt="LiteCord">
</picture>

**A lightweight, native Discord client for Windows, Linux and macOS, written in Rust.**<br>
No Electron and no browser engine: one small program that looks and feels like Discord.

<h2><a href="https://heyenvy.github.io/LiteCord/">Download LiteCord</a></h2>

Windows · macOS · Linux

![Rust](https://img.shields.io/badge/rust-1.98%2B-dea584?logo=rust)
![UI](https://img.shields.io/badge/ui-egui%20%2F%20OpenGL-e67e22)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-0078d6)
[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial-ed4245)](LICENSE)

<a href="#download">Installation guide</a> ·
<a href="#screenshots">Screenshots</a> ·
<a href="#features">Features</a> ·
<a href="#litemods">LiteMods</a> ·
<a href="#privacy-and-security">Privacy</a> ·
<a href="#build-from-source">Build</a> ·
<a href="#faq">FAQ</a>

<img src="docs/ad/litecord-ad-preview.webp" width="900" alt="Preview of the LiteCord ad: the window in 3D, the see-through look and the built-in mods">

<b>Download the 30-second ad with sound:</b> <a href="https://github.com/heyEnvy/LiteCord/raw/main/docs/ad/litecord-ad.mp4">wide</a> or <a href="https://github.com/heyEnvy/LiteCord/raw/main/docs/ad/litecord-ad-vertical.mp4">vertical</a> (8 MB each)<br>
<sub>Music: <a href="https://incompetech.com">"Nowhere Land" by Kevin MacLeod</a>, <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>, edited to fit the video.</sub>

</div>

> [!WARNING]
> LiteCord is unofficial and not made or endorsed by Discord. Third-party clients are against
> Discord's Terms of Service and could get your account flagged. Use it at your own risk.

## Why LiteCord

Discord's own app is a web page in a Chromium shell. LiteCord draws the same interface natively
with [egui](https://github.com/emilk/egui) and OpenGL, so it starts quickly and stays out of the
way of your games and your RAM.

Measured on Windows 11 with version 1.1.1, logged in to a real account and idle in the tray:

| | LiteCord 1.1.1 |
| --- | --- |
| Processes | 1 (a WebView2 helper runs only while you log in) |
| Memory | 36 MB in RAM, 24 MB of it private |
| CPU, idle | 0% over a 20-second sample |
| Installer | 84 MB, about the size of the installed program (83 MB), because nothing is compressed |

Memory grows while you are in a call or a busy server. To watch what LiteCord uses, live, open
**Settings → LiteCord → Process Viewer**.

## Screenshots

<img src="docs/screenshots/chat.png" width="900" alt="LiteCord showing a server's chat, channel list and member list">

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/transparent.png" alt="The see-through Transparent look over a wallpaper"><br><sub>The Transparent look: a see-through window over your desktop.</sub></td>
    <td width="50%"><img src="docs/screenshots/layout-custom.png" alt="A custom layout with the member list on the left and the server list, channel list and user panel on the right"><br><sub>Your own layout: the lists and the user panel can sit on either side.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/layout-row.png" alt="The server list as a row across the top of the window"><br><sub>The server list as a row across the top or bottom.</sub></td>
    <td><img src="docs/screenshots/appearance.png" alt="The Appearance settings with Discord's default and colour themes"><br><sub>Discord's default themes and every Nitro colour theme.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/plugins.png" alt="The LiteMods Plugins page"><br><sub>LiteMods plugins, switched on one by one.</sub></td>
    <td><img src="docs/screenshots/profile.png" alt="A profile card over the chat"><br><sub>Profile cards laid out like Discord's.</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/process-viewer.png" alt="The Process Viewer showing LiteCord's memory, processor use and threads"><br><sub>The Process Viewer shows exactly what LiteCord is using.</sub></td>
  </tr>
</table>

<sub>The screenshots are from demo mode (`--demo`), which runs with simulated servers and no account.</sub>

## Download

**[Download LiteCord for Windows, macOS or Linux](https://heyenvy.github.io/LiteCord/#download)**

You can also download the same installers directly from GitHub.

| [Windows](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup.exe) | [macOS](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup-macOS.dmg) | [Linux](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup-Linux.run) |
| --- | --- | --- |
| Windows 10 and 11 | Apple Silicon and Intel | x86-64 |

Choose your platform and keep the installer. Each time you run it online, it checks
[the latest stable release](https://github.com/heyEnvy/LiteCord/releases/latest)
and verifies the signed app package before installing. GitHub's source archives are for developers.

**Already using LiteCord?** If automatic updates are enabled, keep using the app.
The numbered packages, checksums and signatures under Assets support older versions.
For a new installation, choose one of the three downloads above.

Releases cannot be changed after they are published and come with GitHub's release attestation.
With the [GitHub CLI](https://cli.github.com) you can check that a file is exactly the one
published here:

```sh
gh release verify-asset v<version> <file> -R heyEnvy/LiteCord
```

### Windows

Windows 10 (1903 or newer) or Windows 11. No administrator rights are needed.

**Windows installer.** [Download LiteCordSetup.exe](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup.exe).
Run it while online. It downloads the latest stable Windows package and checks its signature and checksum before opening setup.
You can reuse the same installer for future releases.

- The installer is not code-signed, so SmartScreen may warn you the first time: choose
  **More info → Run anyway**.
- An installed LiteCord keeps itself up to date. Turn that off in **Settings → About**. Running a
  newer installer also updates it, and your settings and login stay.
- Compare the SHA-256 below with the digest GitHub displays next to the file.

  ```powershell
  (Get-FileHash -Algorithm SHA256 .\LiteCordSetup.exe).Hash
  ```

**Scoop.** With [Scoop](https://scoop.sh), in PowerShell:

```powershell
scoop bucket add litecord https://github.com/heyEnvy/LiteCord
scoop install litecord/litecord
```

Scoop updates that copy with `scoop update litecord`; it does not update itself.

### Linux (experimental)

Needs a 64-bit distribution from 2022 or newer: Ubuntu 22.04+, Debian 12+, Fedora 36+ or Arch.

1. Install WebKitGTK 4.1, which the login page needs:

   ```sh
   sudo apt install libwebkit2gtk-4.1-0   # Ubuntu / Debian
   sudo dnf install webkit2gtk4.1         # Fedora
   sudo pacman -S webkit2gtk-4.1          # Arch
   ```

2. Download [LiteCordSetup-Linux.run](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup-Linux.run).
   Open a terminal in your download folder and run these commands without sudo.

   ```sh
   chmod +x LiteCordSetup-Linux.run
   ./LiteCordSetup-Linux.run
   ```

LiteCord appears in your app menu. Reuse the same file to update or run
`./LiteCordSetup-Linux.run --uninstall` to remove it.

<details>
<summary>Good to know on Linux</summary>

- **Your login** is kept in your desktop's keyring (GNOME Keyring or KDE Wallet). Some desktops,
  such as Lubuntu's, do not run one. `install.sh` says so, and without one LiteCord asks you to
  log in at every start. On Ubuntu and Debian this fixes it, after you log out and back in:

  ```sh
  sudo apt install gnome-keyring libpam-gnome-keyring
  ```

- **What works:** chat, voice and video calls, Go Live and everything else. On a Wayland desktop
  LiteCord runs through XWayland.
- **The camera** (any Video4Linux webcam, `/dev/video*`) needs GStreamer's Good plugins:

  ```sh
  sudo apt install gstreamer1.0-plugins-good   # Ubuntu / Debian
  sudo dnf install gstreamer1-plugins-good     # Fedora
  sudo pacman -S gst-plugins-good              # Arch
  ```

  One app uses a webcam at a time: if it does not open, close the other one.
- **Go Live** asks your desktop which screen or window to share (its screen-sharing portal, with
  PipeWire) and needs GStreamer's PipeWire plugin:

  ```sh
  sudo apt install gstreamer1.0-pipewire   # Ubuntu / Debian
  sudo dnf install pipewire-gstreamer      # Fedora
  sudo pacman -S gst-plugin-pipewire       # Arch
  ```

  It encodes on NVIDIA (NVENC) and Intel or AMD (VA-API) graphics when GStreamer's plugins for
  them are installed (`gstreamer1.0-plugins-bad` on Ubuntu and Debian), and on the processor
  otherwise. On an X11 desktop it can also share a whole screen directly, with GStreamer's Good
  plugins. The stream's sound comes from your other applications through PulseAudio's client
  library (`libpulse0`, `pulseaudio-libs` or `libpulse`, which desktops install anyway, also with
  PipeWire). LiteCord starts without it, and a share then has no sound. **Options → Stream
  Audio** in the Go Live window limits the sound to the applications you choose, also while
  you are live.
- **The tray icon:** closing the window leaves LiteCord running in the notification area, as
  Discord does (turn that off in **System → General → Minimize LiteCord to System Tray**). KDE,
  XFCE and Cinnamon show the icon out of the box. On GNOME, install the AppIndicator extension
  first.
- Linux support is still new, so please [report problems](https://github.com/heyEnvy/LiteCord/issues).

</details>

### macOS (experimental)

One app for Apple Silicon and Intel Macs, macOS 11 or newer.

1. Quit LiteCord and open [LiteCordSetup-macOS.dmg](https://github.com/heyEnvy/LiteCord/releases/download/v1.2.2/LiteCordSetup-macOS.dmg).
2. Double-click **LiteCord Setup**, then choose **Install**. The app goes in Applications,
   or your personal Applications folder when you lack write access on a fresh install.
3. Eject the installer and open LiteCord from Applications.

The installer and app are ad hoc signed and have no Apple notarization. macOS may block them
on first launch. Verify the download before using **Privacy & Security** in System Settings.

<details>
<summary>Good to know on macOS</summary>

- After an update macOS may ask whether LiteCord can use its saved login in your Keychain: choose
  **Always Allow**. It asks for the microphone in your first call.
- **What works:** chat, voice calls, Rich Presence and the unread badge on the Dock icon. Go Live
  screen sharing, video attachments, desktop notifications and spell checking are not on macOS
  yet. The camera is experimental: turn it on in **Settings → Experimental → Cameras on macOS**,
  and macOS asks for camera access the first time.
- macOS support is still new, so please [report problems](https://github.com/heyEnvy/LiteCord/issues).

</details>

## Features

### Chat

- Live messages with resume and reconnect. History loads as you scroll up and keeps your place.
- Sending, replies (with a ping toggle), editing (↑ edits your last message), deleting and typing
  indicators.
- Discord markdown: bold, italics, underline, strike, spoilers, quotes, lists, headings,
  subtext, masked links, mentions, custom emoji, `<t:…>` timestamps and code blocks highlighted in
  Discord's colours (Rust, JS/TS, Python, the C family, Lua, shell, SQL, JSON/YAML/TOML, CSS,
  diff and HTML).
- Images, files, embeds, stickers, forwarded messages, polls (a click on an answer shows who voted
  for it) and an audio player for attachments.
- Emoji (Twemoji, jumbo emoji), reactions, and emoji, GIF and sticker pickers.
- Uploads by button, drag and drop or paste, including screenshots and copied files.
- Recording and sending voice messages, with a listen before you send. Discord offers this mainly on
  phones, so using it from a computer could make an account stand out.
- Discord's message menu and hover toolbar, the red NEW line and the "new messages since…" bar.
- Forum channels, threads and the Threads list.

### Servers, DMs and friends

- Servers with folders, categories and per-channel permission checks, so hidden channels stay
  hidden.
- DMs and group DMs, with unread state and mention badges synced with Discord.
- A friends page (online, all, pending, blocked), the quick switcher, invites, muting and
  notification levels.
- LiteCord remembers where you were in every server and chat, also after a restart.
- Desktop notifications and a tray icon.
- On Windows it opens on the monitor, at the place and size it was closed at.

### Voice and video

- Voice channels and calls: mute, deafen, devices, volumes, ping stats and automatic rejoin.
- Input profiles: Voice Isolation (noise suppression with DeepFilterNet3), Studio (no
  processing) and Custom. Echo cancellation uses WebRTC's AEC3.
- Per-person volume (0 to 200 %) and local mute, plus server mute, deafen and disconnect when
  you have the permission.
- Calls pick a nearby voice server, as Discord does, and are end-to-end encrypted (Discord's DAVE
  protocol).
- The private call you are in shows the other person's avatar under the Direct Messages icon,
  one click from its chat.
- Camera video in calls.
- Go Live: share a screen or window at 720p, 1080p or source quality and 15 to 60 fps, with audio
  (Windows 10 version 2004 or newer, or Linux with PulseAudio or PipeWire). Watch other people's
  streams, up to four at once, each in its own tile, or one on the stage with the call below it.
  Semi Fullscreen fills the screen with a stream or camera but keeps the title bar and taskbar in
  reach.
- The soundboard: every server's sounds and Discord's, and you hear the ones others play.

### Profiles and presence

- Profile cards and full profiles: banners, badges, pronouns, bios, roles, mutual friends and
  servers, and connections.
- Names in role colours, role icons, server tags, avatar decorations and nameplates.
- Statuses, custom statuses and activities, which you set from the account menu.
- Rich Presence: games that support Discord's RPC show up as your activity.
- Spotify: see what friends are playing, a controller for your own player and Listen Along.
- Save an avatar or banner at full size, and show profile colour codes (a click copies one).

### Look and layout

- Discord's Dark, Ash and Onyx themes, your account's Nitro client theme and every Nitro gradient
  preset, in Discord's font (gg sans) with a resizable sidebar.
- The **Transparent** look: a see-through window that stays see-through while unfocused, with
  automatic text contrast and text colours of your own. On Windows you can choose Strong, Mica or
  Off for the blur.
- The **layout editor** (the Layout button in the title bar): drag the server list, channel list,
  member list or user panel to a side, or click one to send it across. The server list can also
  run as a row along the top or bottom. Resize the lists, hide a panel with its handle, and Reset
  puts Discord's layout back.
- **Split view**: right-click a channel, a DM or a chat tab to keep that chat open beside the others.
- A Dock-style magnify for the server list, in a column or a row.
- Square avatars, if you prefer them.
- Vencord and BetterDiscord themes through [LiteMods](#litemods).

Not here yet: Activities, and bookmarks, reminders and apps (Discord has no public API for them).

## LiteMods

LiteMods is LiteCord's own client-mod system, inspired by Vencord. Vencord plugins patch Discord's
web code, which LiteCord does not have, so they cannot run as they are. LiteMods gives plugins
native hooks at the same points instead, and popular plugins are ported to them by hand. Switch
them on and configure them in **Settings → LiteMods Plugins**. A plugin that crashes is turned
off instead of taking LiteCord down.

| Plugin | Vencord equivalent | What it does |
| --- | --- | --- |
| MessageLogger | MessageLogger | Keeps deleted messages (red text or overlay) and shows edit history. Ignore lists for users, channels and servers. |
| ClearURLs | ClearURLs | Strips tracking parameters (`utm_*`, `fbclid`, `si`, Amazon `/ref=`, …) from links before they are sent. Custom rules supported. |
| MessageSelect | (none) | Hold Ctrl + Shift to select several messages at once. |
| SilentTyping | SilentTyping | Others do not see "is typing…" from you. |
| NoReplyMention | NoReplyMention | Replies start with "@" off, so they do not ping the author unless you turn it on. Ignore list for channels. |
| TextReplace | TextReplace | Your own `find => replace` rules, run on your messages before they are sent (and edits, if you like). |
| SendTimestamps | SendTimestamps | Write `HH:MM` in a message and it becomes a live Discord timestamp for today, or tomorrow if the time has passed. |
| MemberCount | MemberCount | How many people a server has, and how many are online, in its server-list tooltip and at the top of the member list. |
| PlatformIndicators | PlatformIndicators | Which devices people are on (desktop, mobile, web or console), beside their names in the member list, DMs and chat. |
| AnonymiseFileNames | AnonymiseFileNames | Files you upload get a new name (random letters, one you choose, or the time), keeping the extension and spoiler mark. |
| Unindent | Unindent | Code blocks you send or edit lose the indentation every line shares. |
| ReverseImageSearch | ReverseImageSearch | "Reverse Image Search" in a picture's message menu opens it in Google Lens, Yandex, TinEye, Bing, SauceNAO or IQDB. |
| Translate | Translate | "Translate" in a message's menu opens its text in Google Translate, in your language. LiteCord itself sends nothing. |
| SilentMessageToggle | SilentMessageToggle | While it is on, your messages go out silently, like `@silent`. |
| ReadAllNotificationsButton | ReadAllNotificationsButton | "Read All" under Home marks every server as read. |
| ShowMeYourName | ShowMeYourName | Usernames beside (or instead of) nicknames in chat. |
| TypingIndicator | TypingIndicator | Dots after a channel's name while someone types in it, and who in the tooltip. |
| CallTimer | CallTimer | "Connected for 1:02:03" in the Voice Connected panel. |
| Dock | (none) | The server list magnifies under the pointer like macOS's Dock, in any UI theme. The Transparent theme has it on already. |
| AlwaysTrust | AlwaysTrust | Links to other sites open without the "Leaving LiteCord" prompt. Off unless you switch it on. |
| NoBlockedMessages | NoBlockedMessages | Messages from people you have blocked (and, if you like, ignored) are not shown and do not count as missed. |
| BetterNsfwTag | (none) | An NSFW badge after the name of age-restricted channels. |
| GameActivityToggle | GameActivityToggle | A button beside Mute and Deafen that turns "Share my activity" on and off. |
| BetterFolders | BetterFolders | An open folder's servers get a column of their own beside the server list, plus rules for when folders open and close. |
| NoPendingCount | NoPendingCount | No count badges for incoming friend requests and message requests (each can be kept). |
| BetterGifPicker | BetterGifPicker | The GIF picker opens on your favourite GIFs instead of the trending page. |
| ShowHiddenChannels | ShowHiddenChannels | Channels you cannot see stay in the channel list with a lock, and opening one shows a lock screen. It uses only what Discord already sent and fetches nothing. |
| SpotifyController | (none) | A small player above your username that controls Spotify: play and pause, next and previous, shuffle, repeat, the seek bar and your playlists. Needs Spotify connected to your Discord account and Spotify Premium. |
| FakeNitro | FakeNitro | Server emoji and stickers you cannot use go out as links to their pictures (animated stickers as a GIF made on your PC; Lottie ones cannot be faked), and such links are drawn as the real thing. Every Go Live resolution and frame rate can be picked, though Discord still sets the bitrate. Others see links. |

**Themes.** **Settings → Themes** takes a Vencord or BetterDiscord theme from a URL (a
betterdiscord.app theme page, a GitHub file page or a `.css` link) or from a local `.css` file,
plus your own QuickCSS. LiteCord applies the theme's colours (its `--background-primary`,
`--text-normal` and other variables, and its colours for Discord's main panels), its background
picture, and the font it names if that font is installed on your PC. Layout and shape changes
need Discord's web page, so they are not shown. AVIF pictures are not supported either; the
Themes page says so and suggests a JPEG through QuickCSS.

<details>
<summary>Writing a plugin</summary>

Implement `rencord::Plugin` in `crates/rencord/src/plugins/` and register it in
`plugins::builtin()`. Every hook has a no-op default:

```rust
pub struct NoReplyMention;

impl Plugin for NoReplyMention {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "NoReplyMention",
            name: "NoReplyMention",
            description: "Don't ping people when replying.",
            authors: &["you"],
            vencord_equivalent: Some("NoReplyMention"),
            default_enabled: false,
        }
    }

    fn before_send(&mut self, _cx: &Cx, msg: &mut OutgoingMessage) -> bool {
        if msg.message_reference.is_some() {
            msg.allowed_mentions = Some(AllowedMentions {
                parse: vec!["users".into(), "roles".into(), "everyone".into()],
                replied_user: false,
            });
        }
        true // return false to cancel sending
    }
}
```

Hooks: `before_send`, `before_edit`, `message_create`, `message_update`, `message_delete`,
`typing`, `message_actions` and `run_message_action` (the context menu), `start` and `stop`.
Settings are declared with `SettingDef::{bool, text, select}` and LiteCord draws their UI.

</details>

## Privacy and security

- **Logging in** happens on Discord's own login page (password, 2FA, captcha, QR code, passkey),
  shown in an embedded browser (WebView2 on Windows, WebKitGTK on Linux, WebKit on macOS) that
  closes as soon as you are in. What the page asks of Discord's API, LiteCord sends for it on its
  own connection, so the session token goes straight to LiteCord and never to the page. LiteCord
  keeps it in Windows Credential Manager, your Linux desktop's keyring or the macOS Keychain, and
  sends it only to discord.com.
- **No telemetry.** LiteCord sends none and does not call Discord's tracking endpoints.
- **Blending in.** LiteCord presents itself to Discord as Discord's own web client and paces its
  requests like it, because clients that stand out risk being flagged by Discord's anti-spam.
  That includes your PC's language and time zone, which Discord's login page sends anyway: a
  login that changes them a second after sign-in is one Discord ends.
- **Local data.** So that your account opens instantly, LiteCord keeps a snapshot of it (servers,
  channels, DMs, friends and read states, never the token) and the newest messages of recently
  opened channels. On Windows they are in `%LOCALAPPDATA%\LiteCord`, encrypted for your Windows
  account. On Linux they are in `~/.cache/litecord` and on macOS in
  `~/Library/Caches/dev.LiteCord.LiteCord`, in a folder only your user can open but not yet
  encrypted. Logging out deletes them.

<details>
<summary>Everything LiteCord connects to</summary>

- discord.com and Discord's CDN
- jsDelivr, for the Twemoji images (it sees your IP address and which emoji are drawn)
- the hosts of images, link previews and media players in messages (YouTube, Spotify, Twitch,
  Tenor and so on), as Discord's own client does, and hCaptcha when Discord asks for a captcha
- any theme URL you enter
- Spotify's Web API, for the Spotify controller and Listen Along, with the Spotify token Discord
  keeps for your connected account
- the LiteCord registry, **only if you turn on** Settings → Data & Privacy → **Show that I use
  LiteCord** (off by default). LiteCord then says hello every few minutes with a SHA-256 of your
  user ID, which is what the LiteCord badge is made from, and asks about the profiles you open in
  the same form. The registry stores no IDs, but anyone who already knows an ID can ask whether
  that person uses LiteCord and when they were last seen.
- GitHub (api.github.com and its release downloads), for automatic updates. An installed LiteCord
  asks for the latest release a minute after it starts and every 6 hours, unless you turn that
  off in Settings → About. It sends nothing about you or your account. A new installer is
  checked against the published SHA-256 and a signature made with LiteCord's update key before
  it is installed.

</details>

<details>
<summary>What the Windows installer does</summary>

It installs for your Windows account only, without administrator rights, into
`%LOCALAPPDATA%\Programs\LiteCord`, with a Start menu shortcut, an optional desktop shortcut and an
entry in **Settings → Apps → Installed apps**. A newer installer updates LiteCord in place and
keeps your settings and login. It warns before replacing a newer version with an older one.

Its first page shows where it installs (**Change** picks another folder, with the space it needs
and what is free) and has switches for the desktop shortcut and **Automatic updates** (on by
default, and also under **Settings → About**). An installed LiteCord then downloads each new
release's installer, checks it and installs it silently for the next start. A green **Update
Ready!** button in the title bar restarts into it.

Uninstalling removes the program, its shortcuts and its Installed apps entry. Your settings and
login stay unless you tick **Also delete my settings, cache and saved login**.

For scripts, these install and uninstall silently:

```powershell
LiteCordSetup.exe /S [--dir <folder>] [--no-desktop] [--no-launch] [--auto-update | --no-auto-update]
litecord-uninstall.exe /S [--delete-data]
```

</details>

## Build from source

LiteCord builds on Windows with Rust 1.98 or newer and the MSVC toolchain (Rust's default there).

### 1. Install the tools

Once, in PowerShell:

```powershell
winget install -e --id Rustlang.Rustup
winget install -e --id Git.Git
winget install -e --id Kitware.CMake
winget install -e --id LLVM.LLVM
winget install -e --id NASM.NASM
winget install -e --id Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

- [Rust](https://rustup.rs). Already have it? Run `rustup update`.
- [Git](https://git-scm.com), to get the code.
- [CMake](https://cmake.org), which builds Opus (the voice codec) and BoringSSL. The copy that
  comes with the Build Tools is not enough: the build only finds the one in a full Visual Studio.
- [LLVM](https://llvm.org) and [NASM](https://nasm.us), for BoringSSL, the TLS library that
  LiteCord's connection to Discord is made with, so that it looks like the browser it names. LLVM
  gives its Rust bindings (libclang) and NASM its assembly.
- The [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
  with the "Desktop development with C++" workload: Rust links with them, and they compile Opus
  and OpenH264. Visual Studio with that workload works too.

NASM's installer does not add it to PATH. It installs for your user, in `%LOCALAPPDATA%\bin\NASM`
(older versions in `%ProgramFiles%\NASM`), so add it:

```powershell
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$env:LOCALAPPDATA\bin\NASM", "User")
```

Then open a new terminal so it finds the tools. These should all answer:

```powershell
cargo --version
cmake --version
nasm -v
```

NASM also gives OpenH264, the software video codec for Go Live and cameras, its fast assembly.

### 2. Get the code and run it

```powershell
git clone https://github.com/heyEnvy/LiteCord.git
cd LiteCord
cargo run --release -- --demo   # demo with simulated servers, no account needed
cargo run --release             # log in with your Discord account
```

The first build compiles several hundred crates and takes a while (about ten minutes on a recent
desktop processor). Later builds only rebuild what changed. The program ends up in
`target\release\litecord.exe`, which you can run directly from then on.

### 3. Build the installer (optional)

For Windows updates, `build-installer.cmd` writes the versioned app package
`dist\LiteCordSetup-<version>.exe` and its checksum. The three online installers
stay identical across releases. See the [release guide](docs/releases.md).
The app checks for signed
updates one minute after startup and then every six hours when automatic updates are enabled.

```powershell
.\build-installer.cmd
```

<details>
<summary>Building on Linux</summary>

Install Rust with [rustup](https://rustup.rs) (distributions' own Rust packages are often older
than 1.98), Git and the development libraries:

```sh
# Ubuntu 22.04+ / Debian 12+
sudo apt install build-essential pkg-config cmake nasm clang libclang-dev libwebkit2gtk-4.1-dev libgtk-3-dev \
  libasound2-dev libdbus-1-dev libxdo-dev libpulse-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
# Fedora
sudo dnf install gcc gcc-c++ pkgconf-pkg-config cmake nasm clang-devel webkit2gtk4.1-devel gtk3-devel \
  alsa-lib-devel dbus-devel libxdo-devel pulseaudio-libs-devel gstreamer1-devel gstreamer1-plugins-base-devel
# Arch
sudo pacman -S --needed base-devel cmake nasm clang webkit2gtk-4.1 gtk3 alsa-lib dbus xdotool libpulse \
  gstreamer gst-plugins-base
```

Then build it, and pack it if you like:

```sh
cargo run --release -- --demo         # try it straight away
cargo build --release                 # the program: target/release/litecord
sh packaging/linux/package.sh         # dist/LiteCord-<version>-linux-x86_64.tar.gz
```

`.github/workflows/linux.yml` is the exact recipe GitHub uses for the releases, on Ubuntu 22.04.

</details>

<details>
<summary>Building on macOS</summary>

Install Rust with [rustup](https://rustup.rs), Git, the Xcode Command Line Tools and CMake (on an
Intel Mac optionally NASM too, for OpenH264's fast assembly):

```sh
xcode-select --install
brew install cmake
brew install nasm   # optional, Intel Macs only
```

Then build it:

```sh
cargo run --release -- --demo         # try it straight away
cargo build --release                 # the program: target/release/litecord
```

`packaging/macos/package.sh` turns an Apple Silicon and an Intel build into
`dist/LiteCord-<version>-macos-universal.dmg`. `.github/workflows/macos.yml` is the exact recipe
GitHub uses for the releases, and it starts the app on a Mac to check it.

</details>

<details>
<summary>Good to know</summary>

- `cargo test --workspace` runs several hundred tests.
- `cargo run` and `cargo build` at the root are about LiteCord itself. The Windows installer is
  built only by `build-installer.cmd` (or `-p litecord-setup`).
- A build from source has no LiteCord badge registry unless you give it one: set
  `LITECORD_REGISTRY_URL` to its address before building (`server/README.md` explains how to run
  your own). Everything else works the same.
- Debug builds (`cargo run` without `--release`) work but are slower, and they enable the
  developer switches (`LITECORD_DEV_*`, `LITECORD_DUMP_*`). Release builds compile those out
  unless you pass `--features dev-hooks`.

</details>

<a id="build-problems"></a>
<details>
<summary>If the build fails</summary>

- **"is `cmake` not installed?"**: CMake is missing, or the terminal was open before it was
  installed. Install it (step 1) and open a new terminal.
- **"linker `link.exe` not found"**: the Build Tools are missing the "Desktop development with
  C++" workload. Add it in the Visual Studio Installer (**Modify**).
- **A package "requires rustc 1.98"** (or newer): your Rust is older. Run `rustup update`.
- **btls-sys: "Unable to find libclang"** or **"No CMAKE_ASM_NASM_COMPILER could be found"**:
  LLVM or NASM is missing (step 1), or the terminal was open before they were installed. On
  Windows, NASM must be on PATH (step 1's last command). `LIBCLANG_PATH` can point at LLVM's `bin`
  folder if it lives somewhere else.
- **Windows, with a `-gnu` toolchain** (`rustup show` lists `x86_64-pc-windows-gnu`): LiteCord is
  built with MSVC. `rustup default stable-msvc` switches to it.
- **Linux, "The system library `…` required by crate `…` was not found"**: one of the development
  libraries above is missing. The message names it (`webkit2gtk-4.1`, `gtk+-3.0`, `alsa`…).
- **NASM installed after a first build**: OpenH264 is not rebuilt by itself. Run
  `cargo clean --release -p openh264-sys2` once.
- **Out of disk space**: a release build fills `target` with several gigabytes, and debug builds
  and tests add their own. `cargo clean` empties it.

Still stuck? [Report it](https://github.com/heyEnvy/LiteCord/issues/new?template=bug_report.yml)
(area "Building from source") with the end of the build's output.

</details>

## Project layout

| Folder | What is in it |
| --- | --- |
| `apps/litecord` | The desktop app: UI (egui), account store, background network thread, demo mode |
| `apps/setup` | The Windows installer and uninstaller |
| `packaging/linux` | The Linux package: desktop entry, install script, packing script |
| `packaging/macos` | The macOS app bundle and .dmg, and the smoke test GitHub runs on it |
| `packaging/winget`, `bucket` | The winget manifests and the Scoop bucket. Only Scoop is published so far. |
| `crates/discord` | Discord's data models, REST client with rate-limit pacing, gateway |
| `crates/voice` | Voice calls, camera and Go Live, with end-to-end encryption |
| `crates/rencord` | Plugin API, built-in plugins and the theme translator |
| `crates/vendor` | egui's window loop, renderer and text engine, patched so text looks as it does in Chrome and a frame that changes nothing is not drawn |
| `server` | The optional registry behind the LiteCord badge (a Cloudflare Worker) |

## FAQ

<details>
<summary>Can I get banned for using LiteCord?</summary>

Any third-party client is against Discord's Terms of Service, so it is possible. LiteCord does
what it can to look like Discord's own web client: the same identity, the same request pacing and
no automation. It cannot make guarantees, though.

</details>

<details>
<summary>Is my token safe?</summary>

You log in on Discord's own page. LiteCord stores the token in Windows Credential Manager (on
Linux, your desktop's keyring; on macOS, the Keychain), sends it only to discord.com, never writes
it to its logs or cache, and has no server of its own that ever sees it.

</details>

<details>
<summary>Does it run on macOS or Linux?</summary>

Both, as experimental builds (see [Download](#download)), and macOS on Apple Silicon and Intel.
On macOS, Go Live screen sharing, video attachments, desktop notifications and spell checking are
missing for now, and the camera is an experiment (Settings → Experimental → Cameras on macOS).

</details>

<details>
<summary>There is a black bar at the top and clicks land below the pointer</summary>

Some older graphics drivers (often Intel HD Graphics on Windows) draw a window without Windows'
frame in the wrong place. LiteCord checks for this when it starts and switches to Windows' own
title bar by itself. You can also switch it in Settings → System → Use Windows' Title Bar.

</details>

<details>
<summary>Can I use my Vencord plugins?</summary>

Not directly. Vencord plugins patch Discord's web code, which LiteCord does not have. Popular
ones are ported to [LiteMods](#litemods) by hand, and Vencord and BetterDiscord themes work for
colours, fonts and background pictures.

</details>

<details>
<summary>Why does it look exactly like Discord?</summary>

That is the point: the same Discord you know, without the browser underneath. Sizes, colours,
icons and behaviour are taken from Discord's web client and rebuilt natively.

</details>

## Contributing

Bug reports, ideas and pull requests are welcome. Open an
[issue](https://github.com/heyEnvy/LiteCord/issues) to start. Before a pull request, please run:

```sh
cargo test --workspace
cargo clippy --workspace
```

By contributing you agree that your contribution is released under the project's licence.

## License

LiteCord is a fork of [RustCord](https://github.com/VRonGitHub/RustCord) by VRonGitHub, with its
own name, look and changes. Both are released under the
[PolyForm Noncommercial License 1.0.0](LICENSE):

- You may use it, change it and share it for free, for anything noncommercial.
- Credit is required. Every copy and every project built on LiteCord's code must keep this line
  (LiteCord is built on RustCord, by VRonGitHub):
  `Required Notice: Copyright (c) 2026 VRonGitHub (https://github.com/VRonGitHub/RustCord)`
- Commercial use is not allowed: you may not sell LiteCord or a version of it, or use it to make
  money.

The voice crate (`crates/voice`) is adapted from an MIT-licensed project and stays under
MIT OR Apache-2.0 (see its [NOTICE](crates/voice/NOTICE.md)). Third-party code and assets keep
their own licences: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Discord's name, logo,
artwork and fonts belong to Discord Inc. and its licensors and are not covered by LiteCord's
licence.

<div align="center">
<sub>Made with Rust. Not affiliated with Discord Inc.</sub>
</div>
