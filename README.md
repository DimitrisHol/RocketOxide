# RocketOxide

A fast desktop client for Rocket.Chat, written in Rust. Messages are stored in SQLite on your PC, so opening a stored chat and searching don't wait for the server.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/benchmark-dark.svg">
  <img alt="RocketOxide next to the official client: starts in 210 ms instead of 2.3 s, opens a chat in 13 ms instead of 433 ms, and needs 80 MB of memory instead of 795 MB" src="docs/benchmark-light.svg">
</picture>

<details>
<summary>The numbers, and how they were measured</summary>

| | RocketOxide | Official client (web) |
|---|---|---|
| Start, until a chat made in the meantime is in the list | 210 ms | 2.3 s |
| Open a chat for the first time since the start | 13 ms | 433 ms |
| Open a chat again | 9.9 ms | 156 ms |
| Find a chat, after the last letter | 9.4 ms | 185 ms |
| Processor time for one typed letter | 3.1 ms | 7.3 ms |
| Processor use while scrolling, of one core | 23% | 51% |
| Processor use with a chat open and nothing to do | about 1% | under 1% |
| Memory | 80 MB | 795 MB |

Measured on 23 December 2026 on one Windows 10 PC, against the local test server (Rocket.Chat 8.5.5) with a round trip of 135 ms added. Both had the same user and chats, a window of 1300 × 820, and the same steps. Each number is the median of 3 to 6 tries.

- **The official side is its web client, in Microsoft Edge with an empty profile and no window on screen.** The official desktop app shows that same client in a window of its own, but it can't be started beside the one in daily use. Its own start and memory are not in these numbers. In daily use on a real server the same day, the desktop app (4.17.3) had 1,496 MB of memory after 9 hours, and RocketOxide 143 MB after 2 hours.
- **Most of the gain is storage, not Rust.** RocketOxide keeps messages on the PC, so a stored chat opens without asking the server. The official client asks each time it starts, which takes at least one round trip. On a server closer by, the difference is smaller.
- It is our own benchmark. To repeat it: `testserver/bench.js`.

</details>

**Status:** usable every day: reading, searching, writing, pictures and files, threads, reactions, unread marks, forwarding, previews of links, pop-ups and two chats side by side.

| Folder | What it is |
|---|---|
| `app/core` | Storage, search, the limits on requests, and the live connection |
| `app/ui` | The window |
| `testserver` | A local Rocket.Chat 8.5.5 with made-up data, and the test scripts |
| `docs` | The chart above |

See [PLAN.md](PLAN.md) for the design and the server safety rules.

## Build and run

Needs Rust and Microsoft's C++ build tools.

```
cd app
cargo build --release -p rocketoxide
target/release/rocketoxide.exe
```

The database, fetched pictures, profile photos and `requests.log` are in `%LOCALAPPDATA%\RocketOxide`. The database, pictures and photos are encrypted, with a key that Windows locks to your account on this PC: a copied folder shows nothing, but programs that run under your account could still get at them. The login is kept in Windows Credential Manager. Logging out deletes the stored messages.

With `--read-only`, or a line `read_only = yes` in `settings.txt` in that folder, the app sends nothing and marks nothing as read.

A line `trial = https://chat.example.com` there is for a first try on that server. The app is read-only then, shows no pop-ups and keeps no login. Five minutes after logging in it logs out by itself and contacts the server no more. The stored messages stay, to look at them.

| Keys | What they do |
|---|---|
| Ctrl+K | Search chats, people and messages, in a box over the window. Before you type, it offers the chats you talked in last. After you open a message, it still has the results |
| Ctrl+F | Search in the open chat. Up and Down go to newer and older messages |
| Ctrl+U | Show or hide who is in the open channel, group or team. A click on someone opens the direct chat |
| Up, Down, Enter | Pick a search result and open it |
| Esc | Close a search, a thread, a picture or a list, or stop quoting or editing |
| Alt+Up, Alt+Down | Previous or next chat |
| Ctrl+\ | Open a second chat beside this one |
| Alt+Left, Alt+Right | Go to the chat on the left or right |
| Ctrl+W | Close one of the two |
| Shift+Enter in the search, Ctrl+click in the chat list | Open that chat beside this one |
| Shift+click in the chat list | Open that chat on the right |
| Drag a chat from the list, or by the top of its side | On the middle of a side it replaces what is there, on the left or right part it opens beside it. With two chats open it replaces one, and dragging one of the two onto the other swaps them |
| Enter, Shift+Enter | Send, or start a new line |
| Up at the start of the message box | Edit your last message. Again, and it goes to the one before. Down at the end goes back |
| @ and some letters, then Enter or Tab | Complete a name |
| : and two letters or more, then Enter or Tab | Complete an emoji |
| Alt+U | Mark the open chat as unread |
| Ctrl+B | Hide the chat list, or show it again |
| Ctrl+M | Minimise the window |
| Ctrl++, Ctrl+- | Make the text bigger or smaller. Ctrl+0 makes it normal again |
| Ctrl+T | Pick a colour theme, or another icon for the app |
| Ctrl+Shift+P | List everything that can be done, with its shortcuts. Type a name or a shortcut, or press one to see what it does |
| Ctrl+F in the list of themes | Add a theme to your favourites, or take it out |

The colour themes are [Omarchy](https://github.com/omacom/omarchy)'s, under its [MIT licence](app/ui/themes/LICENSE). Some colours are adjusted until they are easy to read. Most icons come with the toolkit, and the others are from [Lucide](https://lucide.dev), under its [licence](app/ui/icons/LICENSE).

`/shrug`, `/tableflip`, `/unflip`, `/gimme` and `/lennyface` work as in the official client, and typing `/` shows them. Other commands are not sent.

Move the mouse over a message to react, answer in a thread, quote, forward, edit, delete, or copy it. Links and GIFs have a preview, which the settings can switch off. Right-click a chat in the list to hide it, and for more. Right-click a message to pin it (channels, groups and teams, if the server lets you) or star it (direct chats). The pin or bookmark button at the top of a chat lists them; click one to go to it.

Channels, groups and teams show their announcement under the top bar and their topic beside the name. Right-click the chat to change them, or someone in the members list to change their roles, if the server lets you.

Right-click a chat, or click the three dots that appear on it, to mute it, or to choose what you are told about: every message, only mentions or nothing, separately for this PC, your phone and email. The settings have the same for all chats, and a list of words to be told about, which are marked in messages. The server keeps all of this, so it counts on your phone too.

The button beside the search puts unread chats at the top, or shows all chats in one list, newest first. **Ctrl+,** or the wheel beside your name opens the settings: what you are told about, how pop-ups look, with a button to try them, and fonts to try. Pick several designs for pop-ups and they take turns. A hidden chat comes back with its next message, or when you search for it and open it. To start a direct chat with someone new, search for their name. To send files, use the paperclip, drop them on the chat, or paste a picture.

## Test server

Needs Docker, and a `testserver/.env` file with the logins. That file is not in the repo. The scripts need Node.

```
cd testserver
docker compose up -d
```

| Script | What it does |
|---|---|
| `seed.js` | Fills the server with made-up users, chats and messages |
| `add-tester.js` | Adds users with the same chats as `tester`, so that tests can run side by side |
| `samples.js` | Posts one of everything into a new channel: formatting, pictures, files, a quote, a thread and reactions |
| `emoji-list.js` | Makes `app/core/src/emoji.txt` from the emoji the server knows |
| `delay-proxy.js` | Adds a round trip of 135 ms, on port 3100 |
| `fault-proxy.js` | Used by the tests: adds the delay, misbehaves on command, counts requests, and gives each test its own address |
| `engine-test.js` | Tests the engine, normally and with each kind of trouble |
| `window-test.js` | Clicks and types through the real window |
| `long-run.js` | Leaves the window open for hours and writes down memory use and lost messages |
| `bench.js`, `bench-chart.js` | Measures the app next to the official client, and draws the chart above |
| `cost.js` | Measures what typing, scrolling, the mouse and opening chats cost in processor time |
| `stale.js`, `photo.py` | Checks that nothing on screen stays old, since only what changed is drawn again |
| `window.js` | Used by `window-test.js` to drive the window |
| `typing.js` | Used by the tests: pretends that someone is writing |
| `dump.js` | Prints one user's chats and messages, for the `fill` example |
| `read-check.js` | Checks that reading history doesn't mark a chat as read |
| `privacy-test.js` | Checks that `tester` can't see other people's private chats |
| `probe.js` | Times server calls and checks what arrives live |
| `search-test.js` | Copies the made-up messages into SQLite and times searches |

## Tests

`tester` is for trying the app by hand. The tests use their own users, or they would change each other's unread marks. Run this once in every checkout and worktree, with new names each time:

```
node testserver/add-tester.js engine1 window1
```

```
cd app
cargo test --workspace
```

Engine, against the test server. Names at the end run only those parts, such as `writing readonly avatars`:

```
cargo build --release -p rocketoxide-core --example engine --example peek
node ../testserver/engine-test.js target/release/examples/engine.exe
```

Window, against the test server. It also needs `delay-proxy.js` running. Its parts are `using`, `remembering`, `writing`, `talking`, `pictures`, `sending`, `themes`, `actions`, `avatars`, `keys`, `home`, `menus`, `zoom`, `dragging`, `members`, `arranging`, `kept`, `details`, `telling`, `looks`, `forward`, `links` and `split`. Run `using` alone, because it measures time. `split` does too, and gets its own turn at the end. The `avatars` parts give users and channels photos on the test server, and take them away again. In Git Bash:

```
node ../testserver/dump.js | cargo run --release -p rocketoxide-core --example fill -- <data folder>
cargo build --release -p rocketoxide-core --example peek
cargo build --release -p rocketoxide --features driver
node ../testserver/window-test.js target/release/rocketoxide.exe <data folder> <screenshot folder>
```

What the app stores is encrypted, so the tests look into it with the `peek` example. Build again without `--features driver` before normal use. Wait a minute between window tests, because of the server's limit.

## Licence

[MIT](LICENSE). The colour themes are from Omarchy (MIT, [licence](app/ui/themes/LICENSE)) and the small icons from Lucide (ISC, [licence](app/ui/icons/LICENSE)). RocketOxide is not made by Rocket.Chat or connected to it.
