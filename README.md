# RocketOxide

A fast desktop client for Rocket.Chat, written in Rust. Messages are stored in SQLite on your PC, so opening a chat and searching don't wait for the server.

**Status:** in development. The background engine is written. There is no usable window yet. For now it refuses to connect to anything except the test server on this PC.

| Folder | What it is |
|---|---|
| `app/core` | Storage, search, the limits on requests, and the live connection |
| `app/ui` | The window |
| `testserver` | A local Rocket.Chat 8.5.5 with made-up data |

See [PLAN.md](PLAN.md) for the design and the server safety rules.

## Test server

Needs Docker, and a `testserver/.env` file with the logins. That file is not in the repo.

```
cd testserver
docker compose up -d
```

## Tests

```
cd app
cargo test -p rocketoxide-core
```
