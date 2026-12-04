# rpbot-rs

Discord bot for the RPServer Discord server, a Rust rewrite of the original Python `rpbot` (discord.py).
It is built to run 24/7 on a phone with postmarketOS (Alpine, aarch64, musl) as a single
static binary with low memory and CPU usage.

> Work in progress. Feature parity with the Python bot is the goal of version 1.0.0 – see [PLAN.md](PLAN.md).

## Features

Currently implemented:

- Slash commands `/ping` and `/status` (version, uptime, memory, latency, server count)
- Console logging plus daily rotated log files, crash logs on panic
- Graceful shutdown on SIGTERM / SIGINT

## Requirements

- A Discord application with a bot user ([Developer Portal](https://discord.com/developers/applications)).
  No privileged intents are needed yet.
- Invite the bot with the `bot` and `applications.commands` scopes.
- To build from source: Rust (stable, 1.85+).

## Installation

Download the archive for your platform from [Releases](https://github.com/roman-petruzela/rpbot-rs/releases):

- `aarch64-unknown-linux-musl` – static binary for postmarketOS / Alpine on ARM64 (phone)
- `x86_64-unknown-linux-gnu` – regular Linux PC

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
- `discord.dev_guild_id` – register slash commands only in one server (instant updates, useful for testing).
  Without it commands are registered globally.

## Commands

| Command | Description |
|---|---|
| `/ping` | Gateway and API latency |
| `/status` | Version, uptime, memory usage, latency, number of servers |

## Logs

- `logs/rpbot.YYYY-MM-DD.log` – daily rotated, the last `logging.keep_days` files are kept.
- `logs/crash-<timestamp>.log` – written on every panic with message, location and backtrace.

## Development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

Commits follow [Conventional Commits](https://www.conventionalcommits.org/); `CHANGELOG.md` is generated
with [git-cliff](https://git-cliff.org/) (`git cliff --tag vX.Y.Z -o CHANGELOG.md`).
Pushing a `v*` tag builds release binaries and publishes a GitHub Release.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design.

## License

[MIT](LICENSE)
