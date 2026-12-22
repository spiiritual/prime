# Prime as a workspace of crates

Date: 2026-12-22
Status: approved

## Why

Prime is one crate, organised by type of code and not by feature. `src/ui/app.rs` is 4,510 lines, `shell.rs`
2,388 and `ui/mod.rs` 1,231, and one feature is spread across several of them: Shop is in `ui/data/shop.rs`,
`ui/screens/shop.rs`, `ui/mod.rs` and `ui/app.rs`. Every module can use every other, so rules such as "only this
code changes a login" are only conventions. The user asked for the whole project to be reorganised around crates,
without a `prime-` prefix.

## Goals

- Each area has one crate, and each screen has one folder.
- The compiler enforces which code may use which.
- Moving code changes nothing a user can see, and nothing in `accounts.json`.

## Non-goals

- Fixing bugs or redesigning screens on the way. The login fixes are in
  [their own design](2026-12-22-login-owner-design.md) and build on this.
- Publishing the crates.

## Approaches

- **Folders in one crate.** Least work, but nothing enforces the boundaries.
- **A crate per area, one for the UI. Picked by the user.** Enforced boundaries, for some extra setup.
- **A crate per screen as well.** The screens share app state, messages and widgets, so most of the work would be
  wiring between them. Not worth it now; the folders make it possible later.

## Layout

```
Cargo.toml               the workspace, and the app package `prime`
src/                     the app
  main.rs
  app.rs                 the window, and passing messages to features
  shell/                 header, sidebar, toasts, dialog frame, tray
  widgets/               shared controls and the theme
  accounts/  login/  launch/  shop/  loadout/
  live_match/  aim_trainer/  settings/  presets/
crates/
  accounts/              account profiles, accounts.json, export and import, settings presets
  login/                 everything about logins, no UI
  riot/                  Riot's servers, Riot Client on this PC, chat proxy
  aim/                   the aim trainer game and raw mouse input
  platform/              Windows and file helpers, logs, updates, image cache
```

| Crate | May use |
|---|---|
| `platform` | none of ours |
| `riot` | `platform` |
| `aim` | `platform` |
| `login` | `riot`, `platform` |
| `accounts` | `login`, `riot`, `aim`, `platform` |
| `prime` (the app) | all of them |

`accounts` uses `aim` and `riot` because `accounts.json` also stores the aim trainer's settings and the chat status.
Each screen folder holds that feature's state, messages, data loading and views, and handles its own messages.

## What goes where

| Today | New home |
|---|---|
| `http_error`, `image_cache`, `logging`, `log_export`, `updater`, `file_dialog`, `secret_clipboard`, `single_instance` | `platform` |
| `UnknownFields`, `write_synced` (`storage.rs`), `non_empty_string` (`account.rs`) | `platform` |
| `riot/` except the login parts, `launch.rs` | `riot` |
| `Shard`, `ValorantRegion` (`account.rs`) | `riot` |
| `aim_trainer.rs`, `raw_mouse.rs` | `aim` |
| `riot/launcher_session`, `ui/data/session.rs`, `ui/data/launch_flow.rs` (except `load_accounts`), sign-in requests and redirect tokens | `login` |
| `AccountId`, `AuthSession`, `LauncherSessionBackup` (`account.rs`) | `login` |
| `account.rs` (the rest), `load_accounts` (`launch_flow.rs`), `storage.rs`, `account_transfer.rs`, `game_settings` | `accounts` |
| `ui/` | `src/`, by feature |

Moving the shared types down is what removes today's circular uses: `storage` with `account` and `aim_trainer`, and the
chat proxy with the image cache. `game_settings` goes in `accounts`, not `riot`, because it stores Prime's presets by
account. `riot/content.rs` uses `iced` only for a futures macro, which `tokio` replaces, so `riot` doesn't need `iced`.

### Logins are private to their crate

`login` defines a `Login` type holding the session and the saved login, with private fields. `AccountProfile` in
`accounts` holds one, flattened so `accounts.json` keeps its `session` and `launcher_session` fields as they are.
Other crates can read a login's state but not change it. Functions in `login` take a `Login` and a PUUID, never an
`AccountProfile`.

This comes with the login owner. The move only relocates the existing types.

### Untangling login code from accounts first

`session.rs` takes an `AccountProfile` throughout, which would make `login` and `accounts` use each other. So before any
crate exists, one PR changes those functions to take a small `LoginInput` in its place: the PUUID (if known), region, shard,
session and saved login. `AccountProfile` builds one from its own fields. Region and shard lookup stays with the login code,
since it needs the session.

The PUUID check moves to `login` as one function that `AccountProfile::check_puuid` calls, with today's rules unchanged:
a different PUUID is refused, and an account with no PUUID yet accepts any. Tests that build an `AccountProfile` only to
call these functions build a `LoginInput` instead and keep their assertions. Tests of `load_accounts` and the
`account_with_backup` helper go to `accounts`.

This PR touches the check that keeps one account's login from being used for another, so it is reviewed separately and
contains nothing else.

## Things that would break without an error

1. **Tests could touch the real PC.** Several safety checks use `cfg!(test)`: asking the real Riot Client for a session
   (`ui/data/session.rs`) and moving the real cursor (`raw_mouse.rs`). That is only true in the crate being tested, so
   once they're in other crates the app's tests would run them for real. They become a switch passed in by the caller,
   off in tests, and a test in the app proves it. This is done **before** the code moves.
2. **Prime's own logs would vanish.** The log keeps info lines only from names starting with `prime`. Lines from `riot` or
   `login` would be dropped, leaving Export logs nearly empty. The filter gets the list of our crates, with a test for
   each name.
3. **Most tests and lint would be skipped.** At the repo root, Cargo checks only the root package. CI, the release script
   and `AGENTS.md` switch to `--workspace`. Each PR compares the number of tests run before and after.
4. **Test helpers shared between modules** marked `#[cfg(test)]` aren't visible across crates. They go behind a `test-support`
   feature used only by dev-dependencies.

## Versions, builds and releases

- The version moves to `[workspace.package]` and every crate inherits it, because several send it to Riot or show it.
- Library versions move to `[workspace.dependencies]`, so each is written once. All our crates set `publish = false`.
- `prime` stays the root package, so `prime.exe`, the icon and `target\release\prime.exe` don't change.
- `scripts/release.ps1` reads and writes the workspace version, and commits every changed manifest. It is tried without
  `-Publish` before the first real release.
- The `image-viewer-testing` feature stays in the app.

## Order

The PRs are stacked, and each leaves Prime working. Steps 1, 2 and 4 change no behaviour.

1. **Crates.** First two preparation PRs in today's single crate: the safety switches and log filter, then `LoginInput`. Then
   one PR per crate, from the bottom up: `platform`, `riot`, `aim`, `login`, `accounts`.
2. **Login and launch** out of `app.rs` and `shell.rs` into `src/login/` and `src/launch/`.
3. **The login fixes,** from the login design.
4. **The other screens,** one PR each, starting with the simplest, until `app.rs` only runs the window and passes messages on.

Unfinished branches should be merged or dropped first, since moved files make them hard to merge. Dependabot's open Cargo PR
is merged or closed before step 1.

## Testing

- Every existing test moves with its code and keeps its assertions; only how it builds its input may change. No PR may lower the test count.
- Clippy stays clean across the workspace.
- A saved `accounts.json` with every field set loads and saves unchanged before and after.
- After step 1, a release build is compared with the last one for size, and the app is started by hand to check that
  every tab loads. Anything that closes Riot Client is asked about first.

## Risks

- **Large diffs hide mistakes.** Moves and behaviour changes never share a PR, and moves keep Git's rename tracking.
- **The test safety switches and the PUUID check** are the only known ways this could affect a real account or PC, so they go first.

## Documentation

`AGENTS.md` gets the new layout, the table of which crate may use which, and the `--workspace` commands, in the same PR as
each change.

## Left to the builder

Names inside each crate, how messages are nested per feature, and the order of the remaining screens.
