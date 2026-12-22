# prime

Windows desktop account manager for VALORANT, written in Rust (edition 2024) with Iced 0.14. The Cargo
package and the app are both named `prime`, at the root of a Cargo workspace.

## Commands

```powershell
cargo run                                  # run the app
cargo test --workspace                     # run the tests; without --workspace, only the app's
cargo clippy --workspace --all-targets     # lint; keep it clean
gh workflow run release.yml -f bump=patch   # release from GitHub Actions (see below)
gh workflow run release.yml -f channel=beta # a beta, for people who joined beta only
.\scripts\release.ps1 -UseGeneratedNotes -Publish   # the same release from this PC
```

GitHub Actions: `ci.yml` runs, on pushes to master and on PRs, clippy (warnings denied) with all
targets and again without them (a build without `test-support`), the tests, and `cargo check`,
with and without `--all-targets`, for `prime` and for each crate in `crates/` on its own.
`release.yml` (run by hand; inputs `channel`, `bump`, `version`, `notes`) downloads the latest release so Velopack
can build a delta, then runs `scripts/release.ps1 -Publish`, which pushes the release commit and tag to
master. Pull afterwards. Dependabot opens one grouped Cargo PR weekly and Actions bumps monthly.

## What the app does

Accounts tab:

- Keeps account profiles (display name, Riot ID, PUUID, region and shard) in `accounts.json`.
- Adds accounts by capturing Riot Client's remembered login. "Add new account" clears the live login,
  waits for the sign-in, then asks for a display name. While it waits, it asks the local Riot Client
  every 3 seconds whether anyone is signed in; signed in for 3 checks with no remembered login means
  "Stay signed in" wasn't ticked, and the dialog says so and keeps waiting. The sign-in dialog has a
  "Stay signed in" callout and numbered steps, with no progress toast over it, and Add account's
  prompt shows "Stay signed in" in bold gold. "Add current account" captures whoever is signed in
  now. "Re-capture login" replaces a saved account's captured login.
- Launches VALORANT for the selected account: closes Riot Client and VALORANT, restores that account's
  saved Riot Client `Data`, then runs `RiotClientServices.exe --launch-product=valorant --launch-patchline=live`.
  Launch needs a captured login, and warns first when the game is running or the account is in a match,
  agent select or a lobby. That argument alone may only open Riot Client: Riot can switch auto-start
  off from its servers. So Prime waits until Riot Client is signed in as that account, up to date and
  allows a launch, saves the login it renewed while signing in, and asks once for the game over the
  local API. The button shows what it waits for, and says so when Riot Client needs the player to
  sign in or press Play. A launch ends after 5 minutes without the game, 10 without progress on an
  update, or a minute after Riot Client closes.
- Shows each account's rank, level and penalties, and refreshes its PUUID, Riot ID and shard on request.
- Exports and imports an account, with its captured login, as text. Exports are copied to the clipboard
  without entering Windows clipboard history.
- Settings profiles sub-tab: save an account's VALORANT settings as a named preset, apply a preset to
  any account and restore that account's own settings afterwards. Adding an account can also save its
  settings as a preset.

Shop tab: featured bundles (each with its own countdown), daily offers, Night Market and accessories, with
art, rarity colours and discounts. The wallet balance shows in the header.

Loadout tab: equipped gun skins in the in-game collection order, and a Battle Pass sub-tab sized to
the window: the tier reached, the pass's completion and a rail of chapters on top, the open chapter's
rewards (the current one first; others' art loads when opened), and the next weapon skins ahead.

Aim Trainer tab: red dots that grow until they burst (health 100, a burst costs 15, a
miss 5). The setup modal picks two things. Sensitivity: "VALORANT" turns `0.07° × sens` per raw
mouse count, read with Windows Raw Input (`crates/aim/src/raw_mouse.rs`) because iced drops winit's raw device
events, so Windows pointer speed and acceleration don't matter; "Windows" moves as the desktop
cursor does. View: "3D" keeps the crosshair in the arena's centre and turns the view, as in game
(a crosshair moving over a still view felt wrong at VALORANT's sensitivity); "2D" keeps the view
still and moves the crosshair. Dots are fixed directions in the world, drawn through VALORANT's
103° FOV on this monitor with true perspective, inside a faint grid room so turning doesn't feel
like floating in a void; yaw turns freely and pitch stops at ±89°. In 3D dots appear only in a
fixed zone straight ahead, half the view each way and outlined on the front wall, so none appears
out of sight; in 2D they appear anywhere in the view. With raw counts the cursor is
hidden and held on one pixel. Windows in 3D reads how far the hidden cursor moved on each raw
packet and puts it back at the arena's centre only a quarter of the way to its edge (back after
every packet lost about a tenth of the movement); a pixel turns the view by a pixel's angle at the
centre.
Windows in 2D is Windows' own crosshair cursor, kept inside the arena; a drawn one trailed it by
frames. The reader sums counts and clicks and each frame takes them: a message per count rebuilt
the whole UI up to 1000 times a second and starved the repaints. Clicks are tested where they
happened: each raw click keeps the counts read before it and the frame applies them in order, and
in 2D with the Windows cursor the arena tracks the cursor through each movement event, because
iced gives every event in a batch the cursor from the batch's end. "Play
fullscreen" makes runs borderless fullscreen with only the arena and scores, as a borderless
window a pixel taller than the monitor: one covering it exactly gets its own flip from Windows, and
with vsync that dropped a 144 Hz monitor to about 86 fps with 50 ms frames; pausing or ending a
run puts the window back to its fixed size. Esc, leaving the tab or game over end the run, focus
loss pauses it. Difficulty sets how fast dots come: Easy, Normal (the default) and Hard keep at
most 4, 6 and 11 on screen. Sensitivity, DPI, the three choices, fullscreen
and one best run per difficulty for the whole app are saved in `accounts.json` (`aim_trainer`;
`best` is Hard's, since it predates difficulties).

Live Match: while the selected account is in agent select or a match, a sidebar indicator shows the
map and score and opens the Live Match page (it has no nav item and no Launch button). The page
shows the map, mode, round, server and both teams with names, agents, levels, ranks and the skins
of the 4 weapons picked per column in Settings (Vandal, Phantom, Sheriff and Operator by default).
It polls on the one-minute availability timer only while open and the window is visible, and
each poll is also the account's availability check. Players who
hide their name in game show as hidden, since Riot's name service returns no name for them while
the match runs; the user's own saved accounts are never hidden and fall back to their saved Riot ID.
A "Show hidden details" switch beside the page title (off at every start) shows the levels players
hide (`HideAccountLevel`) and the names of players in streamer mode (`Incognito`). The names come
from the Riot Client running on this PC, signed in as any account; they're looked up right away and
on each poll, and without the Riot Client they show as unavailable, with the reason on hover.

Invisible status: the chat proxy is paused for now (`CHAT_PROXY_PAUSED` in `src/lib.rs`) while VALORANT crashes
with it are looked into: outside tests, launches skip it and the sidebar status control is hidden. Setting the
constant to `false` brings back what follows. Every launch goes through a chat proxy (`crates/riot/src/chat_proxy/`),
the way Deceive does, unless the Settings switch "Route chat through Prime" (on by default, `chat_proxy`) is off.
While that switch is on, or a proxy still runs, Prime shows a sidebar control above the version
label with the status friends see: Online, Mobile or Invisible, so it can be picked before a launch.
A change is saved (`presence_status` in `accounts.json`, written only when not Online), so the next
launch starts with it, and a running proxy applies it at once. If the proxy
can't start and the saved status is Invisible or Mobile, the launch asks before going online; with Online it
launches anyway and warns that the status can't be changed this session. Prime checks Riot Client every
5 seconds while a proxy runs and stops the proxy when Riot Client closes. Quitting Prime drops Riot
Client's chat until Riot Client restarts, so while chat goes through the proxy, quitting (from the
tray too) and restarting for an update ask first. In game, the proxy adds a made-up friend,
"Prime Active!", to the friend list (as Deceive does) who messages the status friends see shortly
after sign-in and on each change. Prime drops anything Riot Client sends to or about that friend,
so Riot's server never sees it.

Settings tab: Riot Client path, "keep in the system tray when closed" (on by default; while minimized or in the tray it
polls every 30 minutes so sessions keep refreshing; the tray menu quits), Live Match's skin columns, client version
(fetched at startup), image cache size and clearing, Export logs, app updates, experiments, and a Riot redirect-token
import as an advanced fallback for API access.

Settings is one page per section, picked from a nav beside it, each setting a row with its control on the right (`src/settings/pages.rs`). General:
the tray switch and the Riot Client path, saved as soon as it's empty or names a file, with no Save
button. Status: the chat proxy switch and the status friends see. Live Match: its skin columns.
Storage: the data folder, image cache size and clearing, and Export logs. About & updates: app updates, the beta
channel and the client version (editable). Experiments, in beta while the build has any. Advanced: the redirect-token import, not
collapsed.

Experiments: features still being tried, for beta only. Stable builds don't show Settings >
Experiments and run without them; beta starts with each on and a switch turns it off.
`accounts.json` keeps the names switched off (`disabled_experiments`), so a name a build doesn't
know is ignored and kept. Each is listed with its Settings label in `storage::EXPERIMENTS`;
`PrimeApp::experiment` checks one. There are none right now: `aim-trainer-modes`,
`interface-refresh` and `settings-pages` have shipped to stable.

Interface: Lucide's loader is the one spinner; busy buttons show it, Shop and Loadout show a centred
state when they can't load yet, missing art and loading items have themed placeholders, Live Match
says "Looking up name…", and dialogs speak for themselves with no toast repeating them.

Logs: Prime logs what it does to `%LOCALAPPDATA%\spiiritual\prime\logs\prime.log` (`logging.rs`;
debug builds write `prime-dev.log`), keeping the last 5 runs: each status it shows, Riot Client
starts with their arguments, every process it ends, the chat proxy's config requests and
connections, the Aim Trainer's raw mouse reader, panics, and the GPU adapter iced picked. Settings >
Export logs (`log_export.rs`, not an experiment, so stable users can send one) zips Prime's logs,
VALORANT's 3 newest logs and crash reports (text only, no `.dmp`), Riot Client's 3 newest logs and a
summary of Prime's settings and Windows version, with every JWT and token value taken out, then
shows the zip in Explorer. It was added because some users say VALORANT crashes with Prime.

One instance: starting Prime while it runs, even from the tray, brings the running window forward
and the new start exits (`single_instance.rs`). Debug builds use their own name, so `cargo run`
works beside an installed Prime.

Updates: Velopack checks the GitHub releases of `spiiritual/prime` at startup and whenever the
window comes back from the tray or a second start (at most every 10 minutes), unless an update
prompt was dismissed. `PRIME_UPDATE_SOURCE` and
`PRIME_UPDATE_CHANNEL` override the source and channel.

Beta: Velopack keeps one feed per channel, stable's `win` and `beta`, and an installed copy follows
the channel it was packaged for, so nothing is saved for it. Settings > Updates has "Join beta" or
"Go back to stable", which checks the other channel and offers its latest release, older or not.
Betas are versioned `x.y.z-beta.N` (before `x.y.z`) and published as GitHub pre-releases, packaged
for beta only. Each stable release is packaged for both, so beta never falls behind, except a
hotfix while beta is ahead, which a channel can't take and the next beta carries. Velopack reads
only the 10 newest GitHub releases, so stable checks skip pre-releases. Features not ready for
stable stay behind an experiment.

## Feature flags

Off by default, so release builds leave it out.

- `image-viewer-testing`: click an image to open it full size.

## Code layout

The workspace is split into crates (`docs/superpowers/specs/2026-12-22-crates-design.md`). The
root package `prime` is the app, and the others live in `crates/`.

| Crate | Holds | May use |
|---|---|---|
| `platform` | Windows and file helpers, logs, updates, image cache | none of ours |
| `riot` | Riot's servers, Riot Client on this PC, chat proxy | `platform` |
| `aim` | the aim trainer game and raw mouse input | `platform` |
| `login` | everything about logins, no UI | `riot`, `platform` |
| `accounts` | account profiles, `accounts.json`, export and import, settings presets | `login`, `riot`, `aim`, `platform` |
| `prime` | the app | all of them |

`login`, `riot` and `accounts` never depend on `iced`, so neither do `platform` and `aim`. The
version and dependency versions are set once, in the root `Cargo.toml` (`[workspace.package]` and
`[workspace.dependencies]`); crates inherit them, set `publish = false` and list only the
dependencies and `windows-sys` features they use. A crate's folder and package names must match,
since CI and `release.ps1` go by the folder. A new crate must also be added to `PRIME_CRATES` in
`logging.rs`, or its info logs are dropped. Helpers that only another crate's tests need are behind
a `test-support` feature, enabled only in `[dev-dependencies]`.

`crates/platform/src/`: `files.rs` (synced writes and atomic replace), `http_error.rs` (request
errors with URL secrets redacted), `image_cache.rs`, `logging.rs`, `log_export.rs`, `updater.rs`,
`file_dialog.rs`, `secret_clipboard.rs`, `single_instance.rs`, `real_pc.rs` (the switch only `main`
turns on; until then `aim`'s cursor calls, active-window lookups and raw mouse reader do nothing,
and the Riot Client's lockfile isn't read, so its local API gets no requests and it never counts as
running), `unknown_fields.rs` (`UnknownFields`) and `lib.rs` (`non_empty_string`).

`crates/riot/src/`: the Riot HTTP client (`client.rs`), endpoints, response models, the public
content API (`content.rs`), JWT claims (`auth.rs`), regions and shards (`region.rs`), the local Riot
Client's API (`local_client.rs`), `launch.rs` (Riot Client processes and windows, and starting the
chat proxy) and the chat proxy for the invisible status (`chat_proxy/`). Its test certificates are
in `crates/riot/tests/fixtures/`.

`crates/aim/src/`: the Aim Trainer's game and saved settings (`game.rs`), and raw mouse input and the
cursor clip (`raw_mouse.rs`). It uses no iced; `src/aim_trainer/mod.rs` converts its types and runs the
reader as a subscription.

`crates/login/src/`: signing in as a Riot account. `lib.rs` has `AccountId`, `AuthSession` and
`LauncherSessionBackup`; `input.rs` `LoginInput`, what sign-in needs from an account
(`AccountProfile::login_input`), and the PUUID check; `requests.rs` the sign-in requests and
redirect-token parsing; `riot_client.rs` the running Riot Client's session; `session.rs` an
account's API session, identity, region and shard; `capture.rs` login capture; `switch.rs`
switching accounts and launching; `game_start.rs` when to ask Riot Client for VALORANT, and what a
launch waits for; `files/` the Riot Client's saved login on disk. It uses no iced,
account profiles, storage or UI. The app writes `::login::` with the leading colons.

`crates/accounts/src/`: the accounts Prime keeps. `profile.rs` has `AccountProfile`, with its rank
and penalties; `storage.rs` `accounts.json` and `storage::EXPERIMENTS`; `loading.rs` loading the
accounts at startup; `transfer.rs` export and import; `presets.rs` (and `presets/`) saved VALORANT
settings. It uses no iced or UI. The app writes `::accounts::` with the leading colons.

`src/`: the app, one folder per feature. `lib.rs` holds the state, `Message`, the subscription and
`run`; `app.rs` startup, Escape and popovers, and how `PrimeApp` handles every `Message` but login's,
launching's and Aim Trainer's (tabs, accounts, settings and presets, Shop, Loadout, Live Match, updates
and storage); `app_data.rs` the helpers features share.
Within a feature, views draw what `PrimeApp` holds and the data files load it, on top of the
`accounts`, `login` and `riot` crates.

- `accounts/`, `shop/`, `loadout/`, `live_match/` and `presets/` (saved VALORANT settings):
  `view.rs` is the screen; `data.rs` (`details.rs` for accounts) its async loaders and view models.
- `login/`: adding, re-capturing, importing and exporting accounts. `mod.rs` has `LoginUi` (its
  state), `LoginMessage` and what launching shares with it; `capture.rs` adding and re-capturing;
  `transfer.rs` export, import and the redirect-token import; `dialogs.rs` their dialogs.
- `launch/`: launching VALORANT as a saved account. `mod.rs` has `LaunchUi` (its state),
  `LaunchMessage`, the check before a launch and the chat proxy launches go through;
  `dialogs.rs` the launch-anyway and launch-online dialogs; `status_menu.rs` the sidebar's status
  control and its menu.
- `settings/`: `pages.rs` the Settings pages and `view.rs` the controls on them.
- `aim_trainer/`: `mod.rs` runs the Aim Trainer and `view.rs` draws it.
- `shell/`: `mod.rs` the header, sidebar, status bar and dialogs; `tabs.rs` picks each tab's view and
  holds what Shop, Loadout and Live Match show when they can't load yet; `tray.rs` the tray icon.
- `widgets/`: `mod.rs` shared widgets, `theme.rs` colours, fonts and icons, and `image_assets.rs`
  content catalogs and cached art.

The app writes `::accounts::` and `::login::` for the crates; `crate::accounts` and `crate::login`
are the features.

Local data: `%APPDATA%\spiiritual\prime\config\` holds `accounts.json`, `launcher-backups\` and
`settings-profiles\`. Downloaded images go in `%LOCALAPPDATA%\spiiritual\prime\cache\images\`.
The chat proxy's certificate is cached in `%LOCALAPPDATA%\spiiritual\prime\cache\chat-proxy-localhost.pfx`
and downloaded again when it's missing, unreadable, out of date or 30 days old (an in-date copy
is kept if that download fails).
`accounts.json` and settings profiles keep fields this build doesn't know (`UnknownFields`,
flattened into every saved struct) and write them back unchanged, so
an older build, or stable after a beta, loads a newer file and loses nothing. A new saved struct
needs an `unknown` too. Imported accounts drop theirs. Settings left at their default aren't
written.

## Rules

- Never store Riot passwords. There is no username/password sign-in, because Riot's direct auth flow
  breaks on captcha and anti-bot checks. Only session tokens are stored, and `Debug` output redacts them.
- Never log a token, password or the local Riot Client's lockfile password. Export logs redacts
  JWTs and known token names as a backstop, not as permission.
- Before using or saving a session for an account, check that it belongs to that account's PUUID.
- Launch belongs on the Accounts tab only. Don't add a launch button to every tab header.
- Shop and Loadout load when their tab opens. Loadout has no refresh button or account level indicator.
- Keep direct dependencies current with crates.io when touching dependency metadata, then let Cargo
  update the lockfile.
- The chat proxy trusts `deceive-localhost.molenzwiebel.xyz` to resolve to 127.0.0.1 and uses the
  certificate Deceive publishes, private key included. Check the name resolves only to loopback
  before each launch, bind proxy listeners to 127.0.0.1 only, and never send that certificate
  anywhere.

## Riot API notes

- Store, wallet, loadout, MMR, penalties, contracts, match, pregame and party requests use the
  undocumented client endpoints described at <https://valapidocs.techchrism.me/>.
- Launcher switching follows the same approach as Assist: keep Riot Client's remembered-login data per
  account and restore it before launching.
- Requests re-authenticate from the captured launcher session when possible. Refreshed sessions and
  entitlement tokens are saved back to the account.
- While the Riot Client on this PC is signed in as an account, that account's requests use the Riot
  Client's own session (`/entitlements/v1/token` on its local API) instead of refreshing a second
  one. Riot asking for Riot Mobile verification before ranked lined up with Prime polling through
  a second session. Checked by hand on 2026-12-21 with 0.3.4: launched from Prime and left open for an
  hour, through a token renewal, ranked still queued with no prompt. The old version wasn't retested,
  so the cause is likely, not proven; a prompt logs `mfaverifymodal` in VALORANT's `ShooterGame.log`.
  A refresh token Riot rejects isn't sent again until Prime restarts.
- Signing the account out anywhere revokes its saved refresh token (`invalid_grant`), and only a
  re-capture fixes it. Signing in or launching the game elsewhere does not revoke it.
- Each account's region is saved after the first Riot Geo lookup and reused; the shard comes from
  it. Refreshing an account forgets the region so the next request looks it up again. A stale
  region gives storefront 404s.
- Identity comes from the access token's subject; `userinfo` is only called by account refresh
  and capture, when a token has no subject, or when no region is saved and there is no ID token for
  Riot Geo.
- The client version comes from the public Valorant version endpoint. Shop and Loadout need it.
- Skin, bundle, currency and weapon names come from the public content API at valorant-api.com.
- Featured bundles are told apart by store bundle ID, even when two resolve to the same content bundle.
- Account level comes from the account XP endpoint when the loadout reports zero.
- Newer weapons need explicit categories: Bandit is a sidearm and Outlaw is a sniper rifle.
- Live Match uses the core-game and pre-game player, match and loadout endpoints, one name service
  batch per match, and one MMR request per player per match (3 at a time). Names are kept in
  memory only. Map, queue and agent names come from valorant-api.com.
- No Riot server reports a match's score or round. They come only from the local Riot Client's chat
  presence (`https://127.0.0.1:{port}/chat/v4/presences`, port and password from its lockfile,
  read per request and never saved). Without it the page says the score is unavailable.
- The server label is the city in the match's `GamePodID`, such as "Ashburn".
- During a match the name service returns blank names for players with `Incognito` (streamer
  mode; `HideAccountLevel` is a separate setting). The local Riot Client's
  `POST /player-account/lookup/v2/namesets-for-puuids` (`{"puuids": [...]}`, v1 is gone) ignores
  streamer mode, so with "Show hidden details" on Live Match names them from it.
- Riot Client's `autoLaunch.disabled` flag, set by Riot's servers and on in every log that shows it
  since 2026-11-22, makes `--launch-product` stop at the Play button (`willAutoLaunch` turns false in
  its log). The local API's `POST /product-launcher/v1/products/valorant/patchlines/live` does what
  Play does. It answers only once the game has started (about 10 seconds), and `/eligibility` under it says
  whether the game may be launched.
- The chat proxy passes `--client-config-url=http://127.0.0.1:{port}` (no quotes) and rewrites
  `chat.host`, `chat.port` and `chat.affinities` in Riot's client config. The real server is the
  player's affinity host from `riot-geo.pas.si.riotgames.com/pas/v1/service/chat`, unless
  `chat.affinity.enabled` is false.

## Tests

- Tests that drive `PrimeApp` through messages live in `src/tests/`, one file per area, with shared
  helpers such as `test_app` in `mod.rs`. Tests of one module's functions live with that module: in an
  inline `mod tests` block, or in a sibling `<module>/tests.rs` (`#[cfg(test)] mod tests;`) once they're
  about half the file. A crate's tests live in that crate. Fixtures for a type live with its tests,
  `pub(crate)` when the app's tests use them; one in another crate is `pub` behind that crate's
  `test-support` feature.
- `app.update` returns lazy `Task`s. Tests assert on state and `task.units()` and never run a task.
- Build apps with `test_app(tempdir)`, and point `app.image_cache` at a tempdir when a test could touch
  it, so tests never touch the real `accounts.json`, Riot Client data or image cache.

## Trying the app by hand

`cargo run` uses the real `accounts.json` and the real Riot Client data. Ask before doing any of these:

- Launch VALORANT, Add new account, Add current account and Re-capture login close Riot Client and
  VALORANT and replace the live login.
- Apply settings profile writes VALORANT settings to a Riot account.
- Delete account, Delete image cache and Download and restart can't be undone.

To see the add-account sign-in dialog without any of that, start a debug build with
`PRIME_PREVIEW_LOGIN_CAPTURE=1` (its first step) or `=2` (its second). Nothing runs behind it;
Cancel works on step 2, and step 1 stays until Prime closes. With Riot Client signed in, step 2
turns to the "Stay signed in" warning after about 9 seconds.
