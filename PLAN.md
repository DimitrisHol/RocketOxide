# RocketOxide: plan

Updated 2026-12-22.

## Decision

We write our own small app. No fork: Rustket is 540,000 lines, and version 1 needs only a handful of server calls. Rustket stays useful as a reference ([AUDIT.md](AUDIT.md)).

- **Language and interface:** Rust with GPUI, the toolkit Discord and the Zed editor use.
- **Storage and search:** SQLite, built into the app.

## Rules

1. A real server must not be harmed. If speed and server safety conflict, safety wins.
2. The new app only talks to the test server until we both agree it is ready, and the real server's admin has said yes.

## Version 1

1. Log in with username and password. SSO comes later.
2. Fetch three lists: channels and groups, direct messages, and everyone's status.
3. Show them on the left.
4. Click one and its messages appear on the right, instantly if they are already stored.
5. Search every stored message as you type.
6. New messages arrive live.

Version 1 only reads. It can't send messages or mark chats as read, which also makes it the safest version to try on a real server first.

**After that:** sending, marking as read, notifications, SSO, threads, reactions, files, shortcuts.

## How it works

- **One live connection for everything.** The server sends the complete text of each new message in any of your chats over one subscription. The open chat and the background chats work the same way.
- **Every message goes into SQLite first.** If that chat is open, it is also drawn on screen.
- **Opening a chat** reads from SQLite. The server is asked only if something is missing.
- **After being offline,** the app asks which chats changed and fetches only those.

### Filling in history

All of these share one budget of 5 requests a minute, with up to 100 messages per request (the server's default maximum).

- **First run:** the latest messages of every chat, newest chats first. About 110 chats take roughly 22 minutes, once.
- **Scrolling back:** older messages load as you scroll and are kept. This goes ahead of everything else in the queue.
- **Chosen chats:** pick chats to download completely in the background.
- **Overnight:** a time window for the big downloads, when few people are online. Eight hours is at most 240,000 messages. The PC and the app have to stay on.

Version 1 has the first two. Chosen chats and the overnight window come right after it.

Limits to know about:

- Local search finds only what has been stored. Older messages need a "search on server" button.
- The database holds only chats you can already open. Tested on 8.5.5: a normal user gets nothing from other people's direct messages or from private groups they are not in, live or by asking.
- It is not encrypted in version 1. Encryption when saving comes later.
- The server also sends messages from public channels you never joined. The app has to ignore those.

## Measured

Test server, with a round trip of 135 ms added:

| What | Result |
|---|---|
| The three lists, fetched together | 169 to 183 ms each |
| Last 50 messages of a chat, from the server | 171 ms |
| Server search, one chat of 20,000 messages | 262 ms |
| Live message reaching the client | 137 to 249 ms after sending |

SQLite on this PC, 42,050 messages:

| What | Result |
|---|---|
| Read the last 50 messages of the biggest chat | 0.05 ms |
| Search all chats at once | 16 to 22 ms |
| Size on disk | 18 MB |

These are database times. Drawing the screen comes on top and is not measured yet. The target is under 50 ms in total.

## Server safety

Every request goes through one limiter inside the app:

| Protection | Rule |
|---|---|
| Allowed calls | Short fixed list. Anything else is refused inside the app. |
| Rate | At most 5 calls a minute per endpoint and 2 at a time. Rocket.Chat 8.5.5's default limit is 10 a minute per endpoint. |
| Connections | One live connection |
| Reconnecting | Waits longer after each failure, up to 60 seconds, with random spread |
| Automatic stop | A "too many requests" reply pauses everything for at least the time the server asks. Three server errors in a row stop the app until restarted by hand. |
| Login | A failed login is never retried automatically |
| Log | Every request is recorded locally, without message text or tokens |

## Test server (running)

In the `testserver` folder. Rocket.Chat 8.5.5, with rate limits on.

- 61 made-up users, 40 channels, 25 private groups, 45 direct chats and 42,050 messages. One channel has 20,000.
- Reachable only from this PC: `http://localhost:3000`, or `http://localhost:3100` with the 135 ms delay added.
- Log in as `tester`. The password is in `testserver/.env`.

## Steps

1. ~~Test server~~ done
2. ~~Install Rust and the C++ build tools~~ done
3. Build version 1 against the test server
4. Test the bad cases: server down, slow, refusing requests, connection dropping, left running for hours
5. Try it read-only on a real server for 5 minutes, with the admin's yes, then read the request log together
6. Add sending and the rest, one at a time

## Open questions

- Does the admin agree to step 5?
- Status changes should arrive over the same live connection. That is not tested yet.
