# rpbot-rs

A general-purpose, self-hosted Discord bot, a Rust rewrite of the original Python `rpbot` (discord.py).
It is built to run 24/7 on low-power Linux devices (e.g. an old phone with postmarketOS or a
single-board computer) as a single static binary with low memory and CPU usage.
All server-specific settings are stored per server, so one instance can serve several servers.

> Work in progress. Feature parity with the Python bot is the goal of version 1.0.0 – see [PLAN.md](PLAN.md).

## Features

Currently implemented:

- Slash commands `/ping` and `/status` (version, uptime, memory, latency, server count)
- SQLite database for runtime data (migrations applied on start), `/backup` for the bot owner
- One-time import of data from the Python bot
- Console logging plus daily rotated log files, crash logs on panic
- Graceful shutdown on SIGTERM / SIGINT

## Requirements

- A Discord application with a bot user ([Developer Portal](https://discord.com/developers/applications)).
  No privileged intents are needed yet.
- Invite the bot with the `bot` and `applications.commands` scopes.
- To build from source: Rust (stable, 1.94+).

## Installation

Download the archive for your platform from [Releases](https://github.com/roman-petruzela/rpbot-rs/releases):

- `aarch64-unknown-linux-musl` – static binary for ARM64 Linux (postmarketOS, Alpine, Raspberry Pi OS, …)
- `x86_64-unknown-linux-gnu` – regular x86_64 Linux

```bash
tar -xzf rpbot-vX.Y.Z-<target>.tar.gz
cd rpbot-vX.Y.Z-<target>
cp config.example.toml config.toml
cp .env.example .env   # put your DISCORD_TOKEN here
./rpbot
```

Or build from source:

```bash
cargo build --release
./target/release/rpbot
```

## Configuration

| File | Purpose |
|---|---|
| `.env` / environment | Secrets only: `DISCORD_TOKEN` (later AI API keys). Never commit it. |
| `config.toml` | Static settings, read-only for the bot. Start from `config.example.toml`. |

- `RPBOT_CONFIG` – path to the config file (default `config.toml` in the working directory).
- `RUST_LOG` – overrides `logging.level`, e.g. `RUST_LOG=debug,serenity=warn`.
- `database.path` – SQLite database file (default `data/rpbot.db`), created on first start.
- `database.backup_dir` – where `/backup` writes snapshots (default `data/backups`).
- `discord.dev_guild_id` – register slash commands only in one server (instant updates, useful for testing).
  Without it commands are registered globally.

## Commands

| Command | Description |
|---|---|
| `/ping` | Gateway and API latency |
| `/status` | Version, uptime, memory usage, latency, number of servers |
| `/backup` | Bot owner only. Writes a database snapshot to `database.backup_dir` and replies with its name and size. The file is never sent to Discord (it holds data of every server). |

## Database

All data changed by commands at runtime lives in SQLite (`database.path`). Migrations are embedded in the
binary and applied automatically on start; there is nothing to run by hand when upgrading.

- Back up with `/backup` (consistent snapshot while the bot runs). Do not copy `rpbot.db` alone while the
  bot is running – recent changes may still be in `rpbot.db-wal`.
- To restore, stop the bot and replace `rpbot.db` with a backup file (delete `rpbot.db-wal` and `rpbot.db-shm`).

### Importing data from the Python bot

Run once, with the bot stopped, for the server the old bot was used in:

```bash
./rpbot import-legacy --guild <GUILD_ID> --from /path/to/rpbot-py
```

It reads `config.json` (log channel, auto-role, voice trigger, voice room name, channel allowlist),
`content.json` (rules text, invite URL, embed colour), `sources/text/quotes.txt` (`text - author` per line)
and `sources/text/8ball.txt`. Missing files are skipped; invalid values abort the import without writing
anything. Running it again adds nothing that is already there.

## Logs

- `logs/rpbot.YYYY-MM-DD.log` – daily rotated, the last `logging.keep_days` files are kept.
- `logs/crash-<timestamp>.log` – written on every panic with message, location and backtrace.

## Development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

SQL queries use sqlx compile-time checked macros. Without a database they build from the committed
`.sqlx/` data (CI sets `SQLX_OFFLINE=true`). After adding a migration or changing a query, update it with
[sqlx-cli](https://crates.io/crates/sqlx-cli) against a local development database:

```bash
export DATABASE_URL=sqlite:data/dev.db
sqlx database create
sqlx migrate add <name>          # new migration in migrations/
sqlx migrate run
cargo sqlx prepare -- --all-targets
```

Commit the new files in `migrations/` and `.sqlx/`. Never edit a migration that has been released –
add a new one instead (applied migrations are checksummed and the bot refuses to start on a mismatch).

Commits follow [Conventional Commits](https://www.conventionalcommits.org/); `CHANGELOG.md` is generated
with [git-cliff](https://git-cliff.org/) (`git cliff --tag vX.Y.Z -o CHANGELOG.md`).
Pushing a `v*` tag builds release binaries and publishes a GitHub Release.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design.

## License

[PolyForm Noncommercial 1.0.0](LICENSE): free to use, modify and share for any noncommercial purpose,
as long as the `Required Notice` line in `LICENSE` (attribution) is kept. Commercial use is not allowed.
Releases up to v0.2.0 were published under the MIT license.
