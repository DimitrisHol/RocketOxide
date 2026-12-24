# RocketOxide: plan

Updated 2026-12-24.

The app is called RocketOxide. Finished work is on `master`. Each new piece gets its own branch.

## Decision

We write our own small app. No fork: Rustket is 540,000 lines, and version 1 needs only a handful of server calls. Rustket stays useful as a reference ([AUDIT.md](AUDIT.md)).

- **Language and interface:** Rust with GPUI, the toolkit Discord and the Zed editor use.
- **Storage and search:** SQLite, built into the app.

## Rules

1. A real server must not be harmed. If speed and server safety conflict, safety wins.
2. The new app talked only to the test server until we both agreed it was ready and the real server's admin had said yes. That was on 23 December 2026. The automatic tests still use only the test server.

## Version 1

1. Log in with username and password. SSO comes later.
2. Fetch three lists: channels and groups, direct messages, and everyone's status.
3. Show them on the left.
4. Click one and its messages appear on the right, instantly if they are already stored.
5. Search every stored message as you type.
6. New messages arrive live.

Shortcuts: Ctrl+K or Ctrl+F to search, Up, Down and Enter in the results, Esc to close search, Alt+Up and Alt+Down for the previous and next chat.

Version 1 only reads. The app can still be started that way, with `--read-only` or with `read_only = yes` in `settings.txt`. Then it sends nothing and marks nothing, which is the safest way to try it on a real server first.

## Enough to use it all day

1. **Send messages.** Enter sends, Shift+Enter starts a new line. Unsent text stays with its chat, also after a restart.
2. **Mark as read.** A chat counts as read after one second in view: newest messages on screen, in the window in front. Passing by with Alt+Down marks nothing.
3. **Mark as unread.** Alt+U, a right click on the chat, or "Mark as unread from here" on a message. It stays unread until you open the chat again.
4. **Pop-ups and a count.** The server decides what pops up, from your own notification settings there. They show the photo of who wrote, with the app's icon on its corner. The settings offer six looks: the plain one is drawn by Windows, and the five with a backdrop by the app itself, because Windows puts nothing behind the text. Those are in Windows' list too, and stay away when Windows has pop-ups turned off or a full-screen program runs. The unread count is in the window's title and on the taskbar button.
5. **Themes.** Omarchy's 24, picked with Ctrl+T or the "Theme" button. "Follow Windows" is the default. Colours that were hard to read are adjusted, and the status dots are always green, amber and red.

6. **Formatting and pictures.** Text looks as it does in the official client, checked against its own parser with 76,000 messages. Pictures show in the chat, larger with a click, and files go to the Downloads folder.
7. **Threads, quotes and reactions.** A thread opens beside the chat, or instead of it in a narrow window. The chat shows each answer as one line. A quote is one line above its answer, with the photo and name of who wrote it, and a click goes there.
8. **Editing and deleting** your own messages. Deleting asks first. Up at the start of the message box edits the last one, and then the ones before it, as in the official client. A message with unsaved changes is not left that way.
9. **@names and new direct chats.** People the app knows are suggested at once. The server is asked for others after a short pause in typing. Emoji are suggested the same way after a colon and two letters.
10. **Sending files.** With the paperclip, by dropping them on the chat, or by pasting a picture. Up to 10 at once, sent one after the other. The text goes with the first one.
11. **Profile photos** of people, channels and private groups, in the chat list, the messages and the suggestions. Without one there are initials.
12. **Hiding chats,** with a right click. The next message brings a chat back, as in the official client.
13. **Who is typing,** above the message box. The app doesn't tell others when you type.
14. **Search in one chat** with Ctrl+F. It looks at the stored messages, and says how far back they go. One click downloads the rest of the chat in the background, and what is found there appears by itself.
15. **All actions and shortcuts** in one list with Ctrl+Shift+P. It finds them by name or by shortcut. A test fails if a shortcut is missing there.
16. **Two chats side by side,** each with its own message box, thread and search. The keys go to the side with the line on top. Both count as read while they are in view. Below 900 pixels only that side shows. A chat can be dragged there from the list or by the top of its side: the middle of a side replaces its chat, the left and right parts open it beside that one, and with two chats open it always replaces one. A chat that is open already swaps sides with the other. While dragging, the side goes dark and says what will happen. The code allows for more than two.
17. **Hiding the chat list** with Ctrl+B. The next start shows it again. While it is hidden, a line above the chat says when the app is offline.
18. **Teams, Channels and Direct messages** as in the official client, each with the newest chats first. A click on a heading folds it, and it stays that way. Unread chats keep their place, with a number or a dot, and the names of the others are a little weaker. The button beside the search changes that: **unread chats at the top,** and all chats **by time instead of by type.** Small icons tell teams, channels and private groups apart.
19. **Your own photo, name and status** at the bottom of the chat list. A click there sets Online, Away, Busy or Offline, and a change made in another client shows too.
20. **The app's icon.** Four to choose from, under the list of themes. The window and the taskbar change at once. The exe file always shows the first.
21. **Favourites,** in a group of their own above the teams. A right click on a chat adds it, or the star above its messages. They are kept on the server, so other clients show the same ones.
22. **The search** in a box over the window: chats and people in one list, then messages. **Recent chats** show before anything is typed: where you wrote last, or where someone wrote to you alone. Up, Down and Enter pick one.
23. **A home page** while no chat is open, with favourites, unread and recent chats, each chat once. The arrow keys and Enter work there, and typing starts a search.
24. **A right click on a message** quotes it as other clients do, puts its text in the message box as a `> "quote"`, or adds a reaction. Reactions have a + beside them for another one.
25. **Text size** with Ctrl and + or -, in ten steps, and Ctrl+0 for normal. The rest of the window grows with it, and it stays that way.
26. **Who is in a channel, group or team,** with Ctrl+U or the button above the messages: a list on the right, whoever is online first, with photo and status. A click opens the direct chat. The server is asked when the list opens, at most once a minute per chat, for up to 300 people.
27. **Notifications,** kept and decided by the server, so they count on the phone and in the official client too. A right click on a chat mutes it, or opens all of its settings: which messages to be told about on this PC, on the phone and by email, the sound, whether `@all` and `@here` count, and whether the number of unread messages shows. The settings page has the same for all chats. A muted chat has a small bell with a line through it, and stands out only when the user is mentioned.
28. **Highlighted words,** in the settings page: the user is told when someone writes one, and they are marked in messages. Whole words only, in small or capital letters, by the same rule as the server's.
29. **The app's own title bar** in the colours of the theme. Windows still does the moving, snapping and resizing. **Three dots** appear on a chat in the list under the mouse, and open the menu of a right click.
30. **Settings** in three parts: notifications, pop-ups and look. Several designs for pop-ups can be picked, and they take turns. The fonts there are only to try: once one is chosen, it becomes the font of the app, and the choice goes away.
31. **Previews of links and GIFs,** below the message, for what the server has found out about a link. A switch in the settings turns them off.
32. **Forwarding** a message to other chats, with a comment. As in the official client, everyone there sees its text and the thumbnails of its pictures, also people who can't open the chat it came from.
33. **Downloading a file again:** once it is on the PC, the file can be opened, shown in its folder, or downloaded once more.

**To do next:**

- [ ] **Hide the current chat with Ctrl+H, with an Undo button.** The button is a rectangle that shows for 10 seconds. A colour fills it from left to right as the time passes, and when it reaches the right edge the button disappears. Undo brings the chat back and opens it again where it was. "Hide" in the right-click menu and in the list of actions gets the same button. Hiding another chat meanwhile starts the 10 seconds again, for that chat. Ctrl+H is free, and the app can already hide a chat and bring one back, so the button and its timer are the new part.
- [ ] **"Hide" first** in the right-click menu of a chat.
- [ ] **Icons** for themes, shortcuts and logging out.
- [ ] **Scrolling with the middle mouse button,** as in a browser: press it, move the mouse away from there, and the list or chat scrolls that way.
- [ ] **An open picture** gets bigger and smaller with the mouse wheel, towards the mouse, and can be moved around while it is larger than the window.
- [ ] **An emoji selector** at the message box, with a search.
- [ ] **The settings page:** its parts on the left with icons, and larger, with a scroll bar that shows when there is more.
- [ ] **Several designs for pop-ups:** the first time, the page says over the designs that several can be picked and take turns, and asks for two.
- [ ] **Text size as a number** in the settings, beside Ctrl and + or -.
- [ ] **Switches that are off** can be seen in every theme. In Kanagawa they can't.
- [ ] **GIFs from Giphy** show in the chat. Now there is only a link.
- [ ] **`/giphy`** sends one.
- [x] **Searching a chat's whole history:** a download in the background of what is not on this PC yet, started from the search in the chat.
- [ ] **Releases on GitHub,** so that other people can download the app.

**After that:** a shortcut to change your own status, such as a small list with Online, Away, Busy and Offline where the arrow keys or 1 to 4 pick and Enter applies, commands such as `/invite`, SSO, a "search on server" button, choosing chats to download completely, the overnight window.

## How it works

- **One live connection for everything.** The server sends the complete text of each new message in any of your chats over one subscription. The open chats and the background chats work the same way. For the chats on screen the app also listens for deletions and for who is typing, once they have been open for 2 seconds.
- **Every message goes into SQLite first.** If that chat is open, it is also drawn on screen.
- **Opening a chat** reads from SQLite. The server is asked only if something is missing.
- **Starting:** the stored chats show at once. The app asks for the chat list and the open chats while it is still connecting, and only for what changed since the last time. The whole list is asked for when that was more than 20 hours ago, after an update of the app, or when a chat is gone. What arrives before the live connection is ready is shown, but asked for once more after it, so nothing falls in between.
- **After being offline,** the app asks which chats changed and fetches only those.
- **Drawing:** the chat list and the messages of each side are parts of their own, drawn again only when something in them changed. Typing a letter draws the message box and nothing else.
- **Edits and deletions** that were missed: once the chat on screen has been open for 2 seconds, it is compared with the server.
- **Fetching history marks nothing as read.** Checked on 8.5.5 for the call the app uses, `loadHistory`, which is the one the official client uses too. Only the rule above does.
- **Sending** goes over the live connection, one message at a time, so the order holds. A message shows at once in grey, and counts as sent only when the server returns it or it comes back live.
- **A message that fails** stays, with the reason, "Try again" and "Delete". Nothing is sent again by itself. If the connection dropped halfway, the app can't know whether it arrived. "Try again" keeps the message's id, so the server can't store it twice.
- **Edits, reactions and deletions** show at once, and are taken back with the reason if the server refuses.
- **Pictures** are fetched only when they are on screen for a moment, and kept on this PC.
- **Pictures in link previews** come from other sites, over https only. A separate client fetches them. It sends nothing about the user, the login or the chat server, and refuses addresses in the local network. The other site still sees the PC's network address, so a setting turns previews off.
- **Profile photos** are asked for only for who is on screen. The server says in the list of who is online, and in the list of chats, who has one and when it changed. Someone it says nothing about is asked for once, and "no photo" is remembered for 7 days. `/avatar` is not part of the API and takes the login as cookies, never in the address.
- **Text that looks like a command,** such as `/invite`, is not sent, because the server would post it as plain text. Only the commands that change nothing but the text work: `/shrug`, `/tableflip`, `/unflip`, `/gimme` and `/lennyface`.
- **On your PC:** the database is in `%LOCALAPPDATA%\RocketOxide` and the login token in Windows Credential Manager. Logging out deletes all stored messages, pictures and photos, and ends the login on the server. If the server can't be reached, the app says that the login stays valid there until it expires.

### Filling in history

A request brings up to 100 messages (the server's default maximum). It is the same request the official client makes for every chat it opens. The server allows a login 10 of them in 10 seconds. The app makes at most 8, and background downloads only go out while there were fewer than 3.

So only the ninth new chat within 10 seconds has to wait, and never longer than 10 seconds. The window shows a countdown. Until 23 December 2026 the app used `channels.history` and its two sisters, where the server allows only 10 a minute, and the wait could be a minute. Stored chats are never affected. Going to another chat cancels the request for the one you left, if it hasn't been sent yet.

- **First run:** the latest messages of every chat, newest chats first. About 15 to 18 chats a minute, so 110 chats take roughly 7 minutes, once.
- **Scrolling back:** older messages load as you scroll and are kept. This goes ahead of everything else in the queue.
- **Chosen chats:** "Download them" in the search of a chat fetches all of its history in the background: 3 requests in 10 seconds, so up to 1,800 messages a minute. It takes turns with the other chats, goes on after a restart, and stops with a click. When many messages came while the app was closed, only the gap is fetched, not everything again.
- **Overnight:** a time window for the big downloads, when few people are online. Eight hours is at most 240,000 messages. The PC and the app have to stay on.

The overnight window is not there yet.

Limits to know about:

- Local search finds only what has been stored. Older messages have to be downloaded first, or will need the "search on server" button.
- Message search ignores accents and capitals in any alphabet. It matches words from their beginning, so "rinter" does not find "printer". A single letter is ignored until a second one is typed. Chat names match from the first letter, anywhere in the name.
- The database holds only chats you can already open. Tested on 8.5.5: a normal user gets nothing from other people's direct messages or from private groups they are not in, live or by asking.
- What is stored is encrypted, see "Encryption". A database that this version has opened can't be opened by versions from before that.
- The server also sends messages from public channels you never joined. The app has to ignore those.

## Encryption

This covers what the app keeps on the PC. The connection is already encrypted (HTTPS).

- **What it is for:** a copied data folder, a backup or a stolen disk shows nothing. It does not help against a program that runs under your own Windows account, because that can ask Windows for the key just as the app does.
- **Database:** SQLCipher, which encrypts the whole file, so also the search index, drafts and unsent messages. Windows' own cryptography does the work (AES-256), through a small part of our own (`app/core/src/cng.rs`), so OpenSSL is neither built nor shipped.
- **Key:** random, made on the first start and kept in the file `key` in the data folder, which Windows locks to your account on this PC (DPAPI, as browsers do for their passwords). The Credential Manager protects its entries the same way, but a file is gone together with the folder, and tests can never touch your key. There is no extra password. If Windows can't unlock it any more, for example after the folder was copied to another PC, the app says so, sets the old database aside, starts empty and downloads again. Only drafts and unsent messages are gone.
- **Moving over:** on the first start the app writes an encrypted copy, compares it with the original, and only then deletes the original. If anything fails, it says so, keeps using the original, and tries again at the next start.
- **Pictures and profile photos:** encrypted one by one (AES-256-GCM) with a second key made from the first, and decrypted in memory to be shown. The file names of photos don't tell whose they are.
- **Not covered:** files you save to Downloads, the text of pop-ups that Windows keeps itself, the photo beside it while the pop-up is on screen or in Windows' list, `requests.log` and `settings.txt`, which hold no messages, and the disk space that the old, readable files used until something else is written there.

Tried with a copy of the 42,221 test messages (22 MB), typical times:

| | Now | Encrypted |
|---|---|---|
| Moving over, once | | 0.5 s |
| Opening the database, with the chat list | 1.2 ms | 2.1 ms |
| Reading a chat for the first time | 0.09 ms | 0.23 ms |
| Reading it again | 0.09 ms | 0.09 ms |
| Searching all messages | 0.43 ms | 0.39 ms |

The window tests search every file in the data folder for stored messages, names and pictures (`readable` in `testserver/peek.js`).

## Measured

Test server, with a round trip of 135 ms added:

| What | Result |
|---|---|
| The three lists, fetched together | 169 to 183 ms each |
| Last 50 messages of a chat, from the server | 171 ms |
| Server search, one chat of 20,000 messages | 262 ms |
| Live message reaching the client | 137 to 249 ms after sending |

SQLite alone on this PC:

| What | Result |
|---|---|
| Search all chats at once, 1,009,560 messages | about 0.3 to 0.6 ms |
| Read the last 200 messages of a chat, 1,009,560 messages | about 0.3 ms |
| Size on disk, 1,009,560 messages | 498 MB |
| Size on disk, 42,065 messages | 21 MB |

The million messages are the test data repeated 24 times. It uses few different words, which is a hard case for search. The index covers beginnings of words of 2 to 7 letters.

The real window, with 42,065 stored messages and the test server behind the same delay:

| What | Typical | Slowest |
|---|---|---|
| Open a stored chat (91 times) | 3.6 ms | 5.6 ms |
| Update the search results after a letter (18 letters) | 3.4 ms | 5.7 ms |

This is the app's own work, from the key press until the picture is ready to be shown. The wait for the screen's next refresh comes on top: up to 17 ms on a 60 Hz screen. That wait still has to be measured. The target is under 50 ms in total.

A sent message is confirmed about 310 ms after pressing Enter, with the delay added. It is on screen before that.

Processor time for small things, before and after the window was drawn in parts (`testserver/cost.js`):

| What | Before | Now |
|---|---|---|
| Typing a letter | 9.5 ms | 1.4 ms |
| One step of the mouse wheel over messages | 6.4 ms | 2.5 ms |
| One step of the mouse wheel over the chat list | 8.2 ms | 2.5 ms |
| Opening a chat | 9.1 ms | 7.8 ms |

After a start, the chat list is up to date 205 ms after the app is opened, instead of 940 ms before (test server, with the delay). That was the app's own clock with another set-up. By the benchmark's stopwatch, from starting the program to the picture on the screen and over https, it is 0.65 s.

A newer drawing engine (`gpui-fast` 0.1.24) was tried and dropped: it crashed while scrolling through messages.

Memory: 72 MB after logging in, 89 MB after opening 100 chats and scrolling far back. The official desktop app was measured at about 1,489 MB, but after running for a day and a half, so the two can't be compared directly. The benchmark measured both after the same start and two chats: 81 MB and 966 MB. While idle in front, the app uses about 2% of one processor core. How much of it is the blinking cursor has not been measured.

## Server safety

Every request goes through one limiter inside the app:

| Protection | Rule |
|---|---|
| Allowed calls | Short fixed list. Anything else is refused inside the app. |
| Rate | At most 5 calls a minute per endpoint and 2 at a time. Rocket.Chat 8.5.5's default limit is 10 a minute per endpoint. |
| Messages of a chat | At most 8 requests in 10 seconds, of the 10 the server allows each login. Others behind the same address keep their share. |
| Pinned and starred messages | Asked for only when their list is opened: the newest 50, at most once a minute. After that they follow the live changes. |
| What the user may do | Two requests per login, right after the chat list, so that the first menu already knows what to offer. The newer call for members with their roles is not used, because it can write on the server. |
| Notifications and highlighted words | Read once per login and each time the settings page opens. Every change is one request, with only what was changed. |
| Pictures and files | A lane of their own, so they never hold up a chat: 2 at a time and at most 20 a minute, of which 18 for pictures |
| Profile photos | A lane of their own: 1 at a time, at most 60 a minute, always in the background and behind whatever the user waits for. Only for what is on screen, at most 1 MB each. Logging out deletes them. |
| Sending files | One at a time, in a lane of its own, at most 5 a minute. The size is checked against the server's limit first, and nothing is sent again by itself. |
| Pop-ups | When many chats write at once, one summary instead of a pile, so Windows stays usable |
| Changes | Sending, editing, marking as read or unread, hiding or showing a chat, looking for people and starting a chat: at most 5 of each in 10 seconds, over the live connection. Rocket.Chat 8.5.5 allows 10. More messages than that wait their turn. Changes also stop while the app is paused or stopped. |
| Connections | One live connection. Only one copy of the app runs per data folder. |
| Reconnecting | A lost live connection is retried by itself, waiting longer each time, up to 60 seconds, with a random part |
| Automatic stop | A "too many requests" reply pauses everything for at least the time the server asks. For ordinary requests, three server errors in a row stop the app until you press "Try again". |
| Login | A failed login is never retried automatically |
| First try on a real server | Only the address in `settings.txt`, only encrypted and only reading. After 5 minutes the app logs out, closes the connection and lets nothing through any more. |
| Log | Every request is recorded in `requests.log`, next to the database, without message text or tokens |

## Test server (running)

In the `testserver` folder. Rocket.Chat 8.5.5, with rate limits on.

- 61 made-up users, 40 channels, 25 private groups, 45 direct chats and 42,050 messages. One channel has 20,000.
- Reachable only from this PC: `http://localhost:3000`, or `http://localhost:3100` with the 135 ms delay added.
- Log in as `tester`. The password is in `testserver/.env`. The tests have their own users with the same chats, made by `add-tester.js`.

## Steps

1. ~~Test server~~ done
2. ~~Install Rust and the C++ build tools~~ done
3. ~~Build version 1 against the test server~~ done
4. Test the bad cases. Server down, slow, refusing requests and the connection dropping are covered by `testserver/engine-test.js`. Running for hours is `testserver/long-run.js`.
5. ~~Try it read-only on a real server for 5 minutes, then read the request log together~~ done on 23 December 2026, for 2 minutes: 59 requests, all answered, none refused. A chat took 0.3 s, typically. The trial stays in the app: one address, only reading, and it logs out by itself.
6. Sending, read marks and pop-ups: work against the test server. On a real server only when its admin agrees to more than the trial.
7. ~~Run the benchmark against the official desktop app~~ done on 23 December 2026, three full runs (`testserver/bench.js`). The numbers are in the README. Worth a look because of it: a letter shows 8 to 10 ms later than in the official app, and it takes the same 40 ms on the nearly empty login window, so the chats are not the cause. The drawing toolkit is the likely one, not yet measured. And the app uses 2% of a processor core while nothing happens.
8. ~~Fetch less at a start~~ done. The server's whole list of permissions was 271 of 330 KB. The app now keeps the few it needs and asks only for changes, as for the chat list. All of it comes once every 20 hours, and after an update of the app.

## Open questions

- Rocket.Chat's default limit of 10 requests a minute per endpoint is counted per network address. If a server sees a whole network as one address, everyone in it shares that allowance. The app stays under the defaults either way.
