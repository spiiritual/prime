# One owner for account logins

Date: 2026-12-22
Status: approved

## Why

Accounts are the part of Prime most prone to failure, because they rely on Riot Client's login flow.
Prime can't stop Riot revoking a login. It can notice, say so, and never damage a login that works.
Today it does none of these reliably:

1. **A dead login looks healthy.** An account is only "captured" or "not captured". A rejected login is
   remembered in memory (`REJECTED_REFRESH_TOKENS`) until Prime restarts, and the row keeps its green
   shield. The main account showed one two months after Riot revoked its login. *(Seen.)*
2. **Launch ignores a dead login.** The check before a launch turns every sign-in error into "couldn't
   check whether it's in a match" and launches. The user lands on Riot's sign-in page, and after 5
   minutes Prime says no VALORANT window was detected.
3. **Network errors say to re-capture.** Any failed renewal does, even when the login is fine.
4. **A fresh capture can be deleted.** If the identity lookup fails right after the sign-in, for example
   on a network error, the captured files are removed.
5. **A renewed login can be lost.** If Riot returns a new refresh token and saving it fails, the token
   is dropped. The write (`fs::write`) isn't atomic either.
6. **Renewals and file swaps can collide.** A background renewal that finishes after a launch, sync or
   re-capture replaced the files writes its token over the newer login.
7. **Prime can open a second session during a launch.** Between handing a login to Riot Client and Riot
   Client signing in, the local API doesn't answer, so a background poll renews the same login. A second
   session is the likely cause of the Verify Account prompt that 0.3.4 fixed.
8. **An older login can replace a newer one.** Launching first copies Riot Client's login over the
   account's saved one without checking which is newer, so it can replace a just-imported login.

Only 1 has been observed. The rest come from reading the code, and each gets a failing test before its
fix. One that can't be made to fail is dropped, and the plan says so.

The common cause is that nothing owns a login. The session is written in five places and the saved login
in six, across `app.rs`, `data.rs`, `launch_flow.rs` and `account.rs`.

## Goals

- Every account shows whether its login works, and that survives a restart.
- Prime says "re-capture" only when Riot has rejected the login or its files are missing.
- Prime never replaces a working login with an older or rejected one, and never drops a new one.
- A launch with a dead login stops before anything is closed and offers a re-capture.
- Prime doesn't renew a login Riot Client is using or is about to use.
- Existing accounts carry over with no re-capture. Older builds can still read `accounts.json`.

## Non-goals

- Rewriting storage. Reorganising the rest of Prime is in the crates design.
- Password sign-in, or re-capturing without the user.
- Preventing revocation. Signing out elsewhere still kills a login.
- Changing the export format, the chat proxy or how often accounts are polled.

## Anti-goals

It has failed if it asks for a re-capture that wasn't needed, brings back the Verify Account prompt, or
blocks a launch that would have worked.

## Approaches

- **A. Patch each failure.** Smallest change, but many places still write logins, so the same kinds of
  bug can come back.
- **B. One owner for logins. Picked by the user.** One module does every read, renewal, save and restore,
  one at a time per account, and tracks each login's state. More work, and it touches launch and capture.
- **C. Use only Riot Client's login.** Fewest ways to fail, but shop, rank and match status would stop
  working for accounts that aren't signed in.
- **Signing in through a web view. Ruled out by the user.** VALORANT still launches through Riot Client, so
  Prime needs a login Riot Client accepts either way. The public demos get a website login, which can't
  launch the game and would be a second login per account to keep working.

## Design

### 1. The owner

The `login` crate from the [crates design](2026-12-22-crates-design.md) holds all login code outside the UI. Its
`lib.rs` offers a cloneable `Logins` handle, created once by `PrimeApp`; its other modules are private. It is the only code that:

- renews a refresh token or asks Riot Client for its session;
- reads, writes, swaps or deletes files under `launcher-backups\`;
- reads, replaces or clears Riot Client's live `Data` folder;
- decides a login's state.

What it offers (names are the builder's to change):

| Operation | Used by |
|---|---|
| `session(account)` | Shop, Loadout, ranks, availability, Live Match, settings, profile refresh |
| `check_for_launch(account)` | the check before a launch |
| `switch_to(account, saved)` | launch: save the outgoing login, restore the target, start Riot Client |
| `begin_capture`, `finish_capture`, `cancel_capture` | Add account, Add current account, Re-capture |
| `sync_live(account)` | when Riot Client signs in as the account |
| `read_for_export`, `import`, `remove` | transfer and Delete account |

Each returns a `LoginUpdate`: the session, the saved login's details, the state and a generation number.
`PrimeApp` applies updates in **one** function, which checks the PUUID and drops an update from an older
generation. `session` and `launcher_session` become readable but not writable elsewhere, so the compiler
enforces this. The generation goes up whenever an account's saved login is replaced or removed.

### Where the code lives

The crates design covers the whole layout and what moves where. For logins:

```
crates/login/src/       no UI code
  lib.rs                Logins and Login, the only way in
  state.rs              login states and saved rejections
  session.rs            choosing and renewing a session
  requests.rs           Riot's sign-in requests: renew, entitlements, user info, redirect tokens
  riot_client.rs        who Riot Client is signed in as, and its session
  capture.rs            capturing a login
  switch.rs             saving one login and restoring another for a launch
  transfer.rs           the login files in an account export or import
  files.rs, files/      the saved and live login folders

src/login/              the login screens
  mod.rs                its state, messages and update
  capture.rs            Add account, Add current account, Re-capture
  transfer.rs           export, import, redirect token
  dialogs.rs            their dialogs
  status.rs             the state shown on rows, the card and the switcher

src/launch/             launch handlers and dialogs; asks Logins to check and switch
```

### 2. Locking

- One async lock per account covers read token → ask Riot → save the new token. Requests that arrive
  while one runs wait and share its result, so an account never renews twice at once.
- One lock for the live folder. Launches and captures hold it alone while they close Riot Client, swap
  files and start it again. Renewals share it, so a launch waits for running renewals and none starts
  until it finishes. It is always taken before an account's lock, so the two can't deadlock.
- Locks are released on drop, so an aborted task can't leave one held. File work inside
  `spawn_blocking` keeps its lock until it ends, because aborting the task doesn't stop it.
- No lock is held while waiting for the user to sign in or for VALORANT's window.

### 3. Login state

| State | When | Accounts row |
|---|---|---|
| In use | Riot Client is signed in as this account, or was just handed its login | `Signed in to Riot Client` |
| Works | Riot accepted the login | `Login works · checked 2m ago` |
| Not checked | Not tried since Prime started | `Login saved · 3d ago`, neutral colour |
| Can't check | Network error, Riot error or rate limit | `Can't reach Riot · will retry` |
| Needs re-capture | Riot answered `invalid_grant`, or the saved files are missing or unreadable | `Needs re-capture`, with a Re-capture button |
| Not captured | No saved login | `Login not captured`, as today |

- Only `invalid_grant` means rejected. Any other refusal is "Can't check" and is retried after 1, 5, 15
  and then every 30 minutes. A refresh or launch the user starts retries at once.
- An imported redirect token with no saved login behaves as today: usable until it expires, not
  launchable.
- "Checked" is the last successful renewal or answer from Riot Client. Using a cached access token
  doesn't count, since one can outlive a revoked login by up to an hour.
- "Needs re-capture" outranks a penalty in the row, since the login has to be fixed first. The penalty
  moves to the row's tooltip.
- The header's account switcher and the selected account's card show the same state. For a dead login,
  the card's Launch button becomes Re-capture login.

**What is saved.** Rejections are saved on the account as `rejected_logins`, a list of
`{ token_key, at_unix, unknown }` holding the newest 4 and left out when empty. `token_key` is the existing
64-bit hash of a rejected token, never the token. It is a list because Riot Client's copy and the saved
copy can each be rejected. The account needs a re-capture only while its *saved* login's token is in the
list, so a re-capture made by an older build clears it. If a Rust update changes the hash, the cost is one extra request. Other states stay
in memory, so polls don't rewrite `accounts.json` every minute. Imports drop the field.

### 4. Getting a session

For each request, in order:

1. If Riot Client's local API says it's signed in as this account, use its session.
2. If the account was just handed to Riot Client, or Riot Client is running with this account's login in
   its live folder, return "Riot Client is starting". Don't renew, and don't use an older token. Polls keep
   the last result and try again. This ends when Riot Client:
   - closes (a leftover lockfile with no Riot Client process counts as closed);
   - signs in as someone else, or drops the login;
   - answers "nobody is signed in" for 60 seconds, or doesn't answer at all for 3 minutes. It isn't using
     the login then, so renewing doesn't open a second session.

   This needs the local API check to tell apart not running, no answer, nobody signed in and signed in as
   someone. Today it returns the same `None` for the first three and for another account.
3. Compare Riot Client's copy of the login with the saved one (section 5). This is a local file read.
4. Use the saved access token if it hasn't expired and belongs to this PUUID.
5. If the saved login's token is known to be rejected, return "Needs re-capture" without asking Riot.
6. Renew under the account's lock.

When a renewal returns a new refresh token, it is written to a temporary file, synced and swapped in, as
`accounts.json` is. If that fails, the renewal still succeeds. `Logins` keeps the token in memory, uses it
for later renewals and launches, retries the write on each use, and shows a warning that the login
isn't saved yet. The token itself is never logged.

If Riot Client is closed and its live folder holds the token just replaced, the new one is written there too,
after the saved copy. Otherwise opening Riot Client directly would send a token Riot has replaced. If that
second write fails, it is retried on the next use while Riot Client is still closed.

### 5. Riot Client's copy and the saved copy

Both can hold a login for the same account, for example after the user signs in directly in Riot Client.
Prime compares them when Riot Client signs in, before using a saved login, before a launch, and before the
live folder is replaced. If the tokens match, nothing needs deciding. If they differ:

- **Signed in:** Riot Client is signed in as the account, so its copy works. Save it.
- **Not signed in:** the copy whose settings file was written last is tried first. If Riot rejects it, try the
  other. Whichever works is saved. An account needs a re-capture only when both are rejected.
- **Riot can't be reached:** the copy already in the saved slot stays. The exception is when Riot Client's
  copy is about to be replaced: then the later one is saved, unless it is known to be rejected.
- A copy for another PUUID is never used or saved under this account.

So signing in directly in Riot Client fixes a dead login with no re-capture, and Launch comes back by itself.

File copies on Windows keep the modified time, so it shows when a captured or synced login was written; the
plan starts with a test that confirms this. Imported files are new, so an import sets the settings file's
modified time to the export's `captured_at_unix`. An old export then can't pass for the newest login.

### 6. Launch

1. **Check, with nothing closed yet.** If Riot Client is signed in as the account, or its login was renewed
   in the last 10 minutes, the login is good. If Riot Client is starting with it, wait for section 4's step 2
   to end, with the button on "Checking…". Otherwise renew it, picking the copy as in section 5.
2. **Act on the result:**
   - *Works or in use:* continue with today's match and VALORANT-running warnings.
   - *Needs re-capture:* stop and ask. Nothing has been closed.

     ```
     Smurf needs signing in again

     Riot signed out the login Prime saved for Smurf. This happens after signing
     out everywhere, a password change, or a long time unused.

                                        [Cancel]  [Re-capture login]
     ```
   - *Can't check:* launch anyway, with "Couldn't reach Riot to check Smurf's login; launching anyway".
3. **Switch** under the live-folder lock: close Riot processes, save the outgoing account's login (section
   5), restore the target, start Riot Client, mark the target as in use.
4. **Wait for VALORANT,** in two stages:
   - *Sign-in, up to 10 minutes.* If Riot Client's window is open but nobody has been signed in for 60
     seconds, say "Riot Client is asking you to sign in. Sign in to Smurf with "Stay signed in" ticked."
     The login is saved as soon as Riot Client signs in, not when the game opens.
   - *Game window, 5 minutes from the sign-in.* If it hasn't opened by then, say "VALORANT hasn't opened yet.
     Riot Client may be updating it." This isn't a failed launch, so the chat proxy keeps running for as
     long as Riot Client does.

A failed launch that got as far as step 3 leaves the target's saved login intact.

### 7. Capture

- After the sign-in, ask the running Riot Client who is signed in and use its session for the identity
  lookup, before Riot Client is closed. Renew the captured login only if it doesn't answer.
- If the lookup fails for any reason except a rejected login, keep the captured files and retry 3 times
  over about 15 seconds. Then the dialog says "Signed in, but Prime couldn't look up the account" with
  **Try again** and **Cancel**. Cancel deletes the files. Closing Prime leaves them for the existing cleanup
  at the next start.
- A re-capture still goes to its own slot and replaces the old login only once the PUUID matches.
- The success message names the account and no longer prints its PUUID.

### 8. Starting up

- If a folder swap was interrupted, leaving `Data.previous` and no `Data`, rename it back before unused
  slots are cleaned up. Do the same for Riot Client's live folder.
- Nothing is migrated. Accounts start as "Not checked", or "Needs re-capture" with a saved rejection, and
  the first poll updates them.

### 9. Logs

Log each state change, renewal result, sync decision (which login won and why) and capture step, using
Prime's account ID. Never log tokens, token hashes or PUUIDs. Export logs then shows why a login failed,
which today's logs mostly can't.

## Shipping

The owner, locks and file safety are bug fixes, so they aren't behind a switch. Neither is the capture retry
dialog: without it, stable could only throw the captured login away. The new row states and launch
dialog go behind a `login-status` experiment, on by default in beta. Without it,
stable keeps today's screens but gets the safer behaviour underneath: a launch with a dead login still
stops, with a toast saying to re-capture. The whole change goes to beta before stable.

It is built as a stack of 4 PRs, each working by itself: the owner and locks, then states, then launch, then
capture. They come after login has its own crate and login and launch are out of `app.rs` (steps 1 and 2 of the crates design).

## Testing

- `Logins` takes the backup folder, live folder, Riot renewal and local API as inputs, so tests use temporary
  folders and scripted answers. No test touches the real Riot Client, `accounts.json` or network.
- One test per numbered problem in "Why", written first and seen to fail.
- Races are tested by pausing a renewal, swapping the files, then letting it finish.
- `accounts.json` round-trips: old file into the new build, and the new field through an older struct.
- UI tests cover each row state, the launch dialog and that a stale update is dropped.

**By hand, asking first,** since these close Riot Client and use real accounts: launch each of two accounts,
switch between them, re-capture one, and launch an account whose login has been revoked. Sign in
directly in Riot Client for an account marked dead and check it recovers. Then queue ranked
in a game launched through Prime and look for `mfaverifymodal` in `ShooterGame.log`.

## Risks

- **Renewing just before a launch** is a new request for some launches, and we don't know how Riot weighs it.
  That is why it's skipped after a recent renewal, and why the ranked check is repeated before stable.
- **We don't know if Riot replaces refresh tokens on every renewal,** or punishes reuse of an old one. The
  design assumes both.
- **Writing a renewed token into Riot Client's folder** is new. It changes the same single value Prime already
  changes in the saved copy, and only while Riot Client is closed, checked again just before the write.
- **A stuck lock** would block an account. Every network call already has, or gets, a timeout, and lock waits
  over 10 seconds are logged.

## Documentation

`AGENTS.md` changes with each PR: the new module, the login states, what is saved, and the rule that only
`Logins` touches logins.

## Left to the builder

Type and function names, how requests share a renewal, icons and exact spacing (following the existing row
styles), and where the test fakes live.
