# Rustket audit

**Update: we decided not to fork. This is kept as a reference.**

2026-12-22, commit `204597e`. I read the source. I did not build it, run it or run its tests, so timings below are worked out from the code and an assumed round trip of 135 ms.

## Verdict

**Fork it, but don't use it as it is.** The network code is good and easy to control. The app would not fix your problem today: while online, it waits for the server on every chat switch. That looks like a small change, because the stored messages and the code to show them already exist.

If the interface disappoints after the fixes, we keep the two network crates (about 46,000 lines) and write our own interface on top.

## What must change before we use it

| # | Problem | Where | Fix |
|---|---|---|---|
| 1 | Stored messages are shown only when offline or during startup. Online, the old chat is dropped and the new one waits for the server. | `rustket-core/src/cache/account.rs`, `seeds_wanted`; `rustket/src/app/rooms.rs`, `open_room` | Show the stored copy at once, then refresh it |
| 2 | Each history load first asks for `rooms.history`, which the code says needs server 8.9. On an older server it then falls back to `loadHistory`, and doesn't remember the failure. That is two round trips, roughly 300 ms, on every switch. | `rocketchat/src/rest/messages.rs`, `load_history_with` | Remember that the call is missing |
| 3 | Every chat opened starts 7 live subscriptions. Its notes put the server's default limit at 40 per 40 seconds, so by the sixth chat within 40 seconds some would be refused. | `rocketchat/src/session/mod.rs`, `watch_room` | Subscribe only after staying in a chat for a moment |
| 4 | There is no overall request limit | `rocketchat/src/rest`, `meteor-ddp/src` | Add our limiter and list of allowed calls |
| 5 | It scans chats for starred messages in the background, up to 6 requests a minute | `rustket/src/workspace/threads.rs` | Turn off |
| 6 | Using flags, Later, reminders or mention groups creates a hidden private group on the server | `rustket/src/workspace/service_sync.rs` | Turn off |

## Server safety

- **One way out.** All REST traffic leaves from five places in one crate, and the live connection opens in one place. A limiter there covers everything.
- **Reconnecting is careful.** Waits grow from 0.5 to 30 seconds with random spread, and a refused subscription waits as long as the server asks.
- **Startup** makes nine requests at once, plus one for every 100 direct-message contacts, plus avatars (up to 12 at a time). We should spread these out.
- **Reading.** By default it marks a chat as read after you have seen the unread messages, not just for opening it.
- **Admin calls** exist in the code. Our allowed list would block them.
- Its own test server runs with rate limiting switched off, so its behaviour at the limits is largely untested. Ours should have limits on.

## Security

- **Tokens** go into Windows Credential Manager. If that fails, it falls back to an unencrypted file unless told not to. We should forbid the fallback.
- **No telemetry found.** Outside hosts are GitHub, for updates, and whatever links and images people post.
- **The updater** is an optional build feature. We leave it out.
- **Dependencies:** 781, all from the public Rust registry. One is a patched copy of a window library; the patch only affects macOS.
- **Build scripts** only set the icon and build flags.
- No `unsafe` code in the two network crates.

## Login

- Password and SSO are both supported. SSO opens the normal browser.
- On older servers it finishes SSO by asking the server repeatedly until the login is done. That has to go through the limiter too.

## Code quality

- About 540,000 lines in six weeks, almost all committed by one person, and largely AI-written.
- Despite that, the parts I read are careful, well explained and consistent. There are about 3,800 tests in the four main crates.
- The risk is upkeep. Nobody can realistically review all of it, and it could be abandoned. We would pin this version and only pull in fixes we need.
- MIT licence: we can change and use it freely if we keep the copyright notice.

## What helps us

Its developer setup includes a Docker test server with SSO, so SSO can be tried without a real server.
