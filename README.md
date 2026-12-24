# RocketOxide

A fast desktop client for Rocket.Chat, written in Rust. Messages are stored in SQLite on your PC, so opening a stored chat and searching don't wait for the server.

**Status:** usable every day: reading, searching, writing, pictures and files, threads, reactions, unread marks, forwarding, previews of links, pop-ups and two chats side by side.

| Folder | What it is |
|---|---|
| `app/core` | Storage, search, the limits on requests, and the live connection |
| `app/ui` | The window |
| `testserver` | A local Rocket.Chat 8.5.5 with made-up data, and the test scripts |

See [PLAN.md](PLAN.md) for the design and the server safety rules.

## Download

For Windows 10 or 11 (64-bit). The [releases page](https://github.com/DimitrisHol/RocketOxide/releases) has a zip for each version. Unpack it anywhere and start `RocketOxide.exe`. There is no installer and it doesn't update itself.

The program is not signed, so the first start shows "Windows protected your PC": click **More info**, then **Run anyway**. On Windows 11 with Smart App Control on, Windows blocks it and offers no way past that.

RocketOxide is an unofficial client: it is not made by Rocket.Chat or connected to it. You need a Rocket.Chat server where you log in with a username and password, because logging in through another service (SSO) is not supported yet. It is made and tested with Rocket.Chat 8.5.5.

## Next to the official app

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="testserver/benchmark-dark.svg">
  <img src="testserver/benchmark-light.svg" alt="Typical times and memory of RocketOxide and the official app. The same numbers are in the table below.">
</picture>

Measured on 23 December 2026 on one Windows PC (Ryzen 5 8600G, 60 Hz screen, Windows 10), with a test server on the same PC and 135 ms of round trip added, against the official app 4.17.3. Median, and fastest to slowest. Bold: won at least four of five comparisons.

| | RocketOxide | Official app | Tries each |
|---|---|---|---|
| Start, until the chats are up to date | **0.65 s** (0.64 to 0.66) | 5.5 s (4.9 to 5.7) | 6 |
| Open a chat, first time since the start (already downloaded) | **74 ms** (67 to 83) | 567 ms (466 to 633) | 12 |
| Open a chat again | **62 ms** (50 to 82) | 84 ms (69 to 445) | 12 |
| Find a chat, after the last letter | **before it** | 703 ms (691 to 715) | 8 |
| Memory after a start and two chats | **81 MB** (80 to 81) | 966 MB (959 to 1,018) | 6 |
| A letter, from the key to the screen | 41 ms (33 to 49) | **33 ms** (24 to 52) | 40 |
| Your message in the chat, after Enter | 43 ms (35 to 48) | 47 ms (33 to 52) | 10 |
| Somebody's message, after it was sent | 172 ms (158 to 220) | 174 ms (168 to 201) | 10 |
| Scrolling, longest standstill | 36 ms (17 to 46) | 45 ms (17 to 65) | 12 |

- **Start:** both apps had been started before that day. The official app also opens the last chat again, RocketOxide shows a start page. With the stored chats and chat list deleted, it is 0.66 s against 6.2 s.
- **Opening a chat** is this fast because RocketOxide has already downloaded it. When it has not, it is slower than the official app: 0.68 s against 0.56 s.
- **Finding a chat:** the result was there before the last letter, typed at about nine letters a second.
- **Memory** is private memory, of all seven processes of the official app.
- **With no distance added,** a start takes 0.30 s against 4.2 s, and opening a chat 74 ms against 292 ms.
- **Where RocketOxide is worse:** opening a chat that it has not downloaded yet. A typed letter shows 8 to 11 ms later, depending on the run. While nothing happens it uses about 2% of one processor core; the official app used 0.2 to 0.6% in five of six measurements, and 3.2% in one.
- **No clear difference:** sending, receiving, scrolling, and coming back after a lost connection, where RocketOxide took 3 to 12 seconds and the official app 2 to 28, and which one was quicker changed from run to run.

This is the third of three full runs that evening, chosen for publication before it started. The apps stayed the same, the benchmark was corrected in between: after the first run how the start and the end of a try are measured, after the second the texts of the messages. Because of those faults the first two runs left out one and two tries of the official app. The typical values in the first six rows differ by less than 10% from the other two runs. Every single value of all three is in [testserver/results](testserver/results). [How it is measured](#benchmark).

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
| Ctrl+H | Hide the open chat. For 10 seconds an Undo button brings it back |
| Ctrl+E | Choose an emoji to write, as with the smiley beside the message box |
| Ctrl+F | Search in the open chat. Up and Down go to newer and older messages. "Download them" fetches what is not on this PC yet |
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
| Ctrl++, Ctrl+- | Make the text bigger or smaller. Ctrl+0 makes it normal again. The settings take a size as a number, from 12 to 24 |
| Ctrl+T | Pick a colour theme, or another icon for the app |
| Ctrl+Shift+P | List everything that can be done, with its shortcuts. Type a name or a shortcut, or press one to see what it does |
| Ctrl+F in the list of themes | Add a theme to your favourites, or take it out |

The colour themes are [Omarchy](https://github.com/omacom/omarchy)'s, under its [MIT licence](app/ui/themes/LICENSE). Some colours are adjusted until they are easy to read. Most icons come with the toolkit, and the others are from [Lucide](https://lucide.dev), under its [licence](app/ui/icons/LICENSE).

`/shrug`, `/tableflip`, `/unflip`, `/gimme` and `/lennyface` work as in the official client, and typing `/` shows them. `/giphy` and some words offer GIFs to choose from, where the server has the Giphy app. Other commands are not sent.

The middle mouse button scrolls as in a browser. In an open picture the wheel zooms towards the mouse, and a large one can be dragged.

Move the mouse over a message to react, answer in a thread, quote, forward, edit, delete, or copy it. Links, GIFs and the pictures that apps and bots attach show below the message, which the settings can switch off. Right-click a chat in the list to hide it, and for more. Right-click a message to pin it (channels, groups and teams, if the server lets you) or star it (direct chats). The pin or bookmark button at the top of a chat lists them; click one to go to it.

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
| `bench.js`, `bench-chart.js` | Does the same day's work in this app and in the official desktop app, times both, and draws a chart. See [Benchmark](#benchmark) |
| `stopwatch/` | Used by `bench.js`: types and clicks for real, and says when the result was on the screen |
| `far-server.js` | Used by `bench.js`: the test server over https with HTTP/2, as far away as wanted, also for opening a connection |
| `day-data.js` | Makes a dozen livelier chats: people with photos, pictures, code, links, quotes, reactions and threads |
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

## Benchmark

`bench.js` compares what using the two apps feels like. It starts a second copy of the installed official app, with a data folder of its own, and never touches the one you use. Both apps do the same work in the same chats, one after the other: start, open chats, find a chat, type, send, receive, scroll back, and catch up after a lost connection.

- One stopwatch for both. A time runs from the click or key press until the result is on the screen, read from the pictures Windows puts together for each window.
- The test server runs on the same PC. A relay in front of it adds https and a round trip of 135 ms, also for opening a connection.
- Starting and opening chats also run with the server next door, and with the stored chats of both apps deleted. That shows how much comes from the distance and how much from what is stored. The official app then still has its browser's own store of program files and pictures.
- The official app talks HTTP/2 to the server, RocketOxide HTTP/1.1. The connection is slow to answer, but not limited in speed.
- Letters and clicks go through Windows like those of a real keyboard and mouse, in windows of the same size.
- A try counts only if the right chat or message is there in the end. Failed tries are counted and shown.
- The report gives the typical, the fastest and the slowest time. It gives a factor only if even the slowest try of one app beat the fastest of the other. If one app won at least four of five comparisons of any two tries, with at least ten tries each, it says by how much, also where this app is worse.

```
node testserver/add-tester.js bench1
node testserver/day-data.js bench1
cd testserver/stopwatch && cargo build --release
cd ../../app && cargo build --release -p rocketoxide-core --example fill && cargo build --release -p rocketoxide --features driver
cd ../testserver
TESTER=bench1 node bench.js ../app/target/release/rocketoxide.exe <data folder>
node bench-chart.js <data folder>/result.json
```

It uses the real mouse and keyboard, so leave the PC alone while it runs, for about 25 minutes. If another window comes to the front, it stops. While it runs, the test server's own address (`Site_Url`) is changed, because the official app takes the addresses of pictures from it.

## Licence

[MIT](LICENSE). The colour themes are from Omarchy (MIT, [licence](app/ui/themes/LICENSE)) and the small icons from Lucide (ISC, [licence](app/ui/icons/LICENSE)). RocketOxide is not made by Rocket.Chat or connected to it.
