# Contributing to LiteCord

LiteCord is a small project, and help is welcome: bug reports, fixes, ports of Vencord plugins
and ideas. This page says how to send them and what to check first.

## Reporting a problem or an idea

- **A bug:** use the [bug report form](https://github.com/heyEnvy/LiteCord/issues/new?template=bug_report.yml)
  and attach the log file it asks for. That is what makes a bug fixable.
- **Something that differs from Discord:** if a screen looks or behaves differently from Discord's
  web client, that is a bug too. A screenshot of both, side by side, is the best report.
- **A feature:** use the [feature request form](https://github.com/heyEnvy/LiteCord/issues/new?template=feature_request.yml).
  Search the open issues first, and add a reaction to an existing one instead of opening a
  duplicate.
- **A question:** the [FAQ](README.md#faq) answers the common ones.

## Before you write code

For anything bigger than a small fix (a new feature, a new dependency, a change that touches many
files), open an issue first. It saves you from building something that cannot be merged.
[good first issue](https://github.com/heyEnvy/LiteCord/labels/good%20first%20issue) and
[help wanted](https://github.com/heyEnvy/LiteCord/labels/help%20wanted) mark places to start.

A change fits LiteCord when it keeps to these:

- **It stays light.** Low memory and CPU use is the reason LiteCord exists. If a change could cost
  either, measure before and after (Settings → LiteCord → Process Viewer, or Task Manager) and put
  the numbers in the pull request.
- **It matches Discord's web client.** Sizes, colours, icons, wording and behaviour come from
  there and are rebuilt natively with egui. Reimplement what Discord does; do not copy its code.
  The only embedded browser is the login page, and it closes once you are in.
- **It stays private.** No telemetry, analytics or crash uploads. The token goes to discord.com
  only, and never into logs, the cache or error messages. A change that contacts a new host says
  why in the pull request and adds the host to "Everything LiteCord connects to" in the README.
- **It does not stand out to Discord.** Requests follow what the web client sends: the same
  endpoints, headers, payloads and pacing (see `crates/discord/src/ratelimit.rs`). No automation,
  no self-bot features, no bulk actions. Try changes in demo mode or by ordinary use, never with
  scripts or loops against a real account, which Discord suspends.
- **It respects accessibility settings.** New screens follow zoom, chat text size, High Contrast,
  Reduced Motion and saturation.
- **It reads cleanly.** Follow the style of the code around it, and leave out dead code,
  commented-out blocks, debug output and local paths. Comments say why, not what. Logic that can
  be tested, such as parsing, markdown and permissions, gets a test.

LiteCord's own text calls the app "LiteCord" and avoids "we" and "I": "LiteCord couldn't load
this channel". Text that exists in Discord keeps Discord's wording.

## Setting up

The README's [build instructions](README.md#build-from-source) list the tools for Windows, Linux
and macOS, and [what to do when a build fails](README.md#build-problems). Then:

```sh
cargo run -- --demo        # simulated servers and messages, no account needed
cargo test --workspace     # the tests
cargo clippy --workspace   # lints
```

Demo mode is the place to work on the interface. It has servers, channels, messages and embeds to
try things on. Debug builds also switch on the developer variables (`LITECORD_DEV_*`,
`LITECORD_DUMP_*`).

The workflows in `.github/workflows` run only when the maintainer starts them, so nothing checks a
pull request for you. Run the tests and clippy yourself before you open one.

## Plugins

LiteMods plugins live in `crates/rencord/src/plugins/` and are registered in `plugins::builtin()`.
The README's [LiteMods section](README.md#litemods) shows the API.

- A plugin starts switched off (`default_enabled: false`). One that relaxes a safety prompt, such
  as AlwaysTrust, must stay off by default.
- A port of a Vencord plugin keeps its name and, where it makes sense, its settings, and sets
  `vencord_equivalent`.
- Add your name to `authors`.
- A plugin sends no request the web client would not send. Opening a page in the user's browser,
  as Translate does, is fine.
- Add the plugin to the table in the README.

## Pull requests

- Keep one topic to a pull request. Small ones get reviewed faster.
- Tick **Allow edits by maintainers**, so small fixes can go straight onto your branch.
- Title it as a plain description of the change, for example "MemberCount and PlatformIndicators
  plugins".
- Leave the version number alone. It changes when a release is made.
- A new dependency needs a reason, because download size and build time matter. Its licence must
  allow use in LiteCord, and code adapted from another project is credited in
  [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Licence

LiteCord is released under the [PolyForm Noncommercial License 1.0.0](LICENSE). The voice crate
is under MIT OR Apache-2.0 (see its [NOTICE](crates/voice/NOTICE.md)). By opening a pull request
you agree that your contribution is released under the same licence as the code it changes.
