# rpbot-rs

A general-purpose, self-hosted Discord bot, a Rust rewrite of the original Python `rpbot` (discord.py).
It is built to run 24/7 on any Linux machine, including low-power ones (a single-board computer, an old
phone), as a single binary with low memory and CPU usage.
All server-specific settings are stored per server, so one instance can serve several servers.

> Work in progress. Feature parity with the Python bot is the goal of version 1.0.0 – see [PLAN.md](PLAN.md).

## Features

Currently implemented:

- Slash commands `/ping` and `/status` (version, uptime, memory, latency, server count)
- Server administration: per-server log channels (general or by kind: members, messages, voice, roles,
  commands, errors), channel allowlist for commands, embed messages
  (rules, announcements) editable in place, giving a role to every member
- Auto-role for new members
- Temporary voice rooms: joining a trigger channel creates a room for the member, empty rooms are
  deleted (also those left behind by a restart); the owner can lock the room or deny members
- Fun commands: `/pero`, `/mince`, `/random`, `/8ball` (default answers included) and quotes per server
- AI chat (Gemini, Anthropic, any OpenAI-compatible API incl. Ollama): answers mentions, replies and
  `/ai`, optionally joins conversations in chosen channels; uses the recent channel history as context
- Music from YouTube and other sites (via yt-dlp): queue per server that survives a restart, the bot
  leaves when the queue is empty or nobody listens; `/jumpscare` plays a sound to a member
- Czech and English, chosen per server with `/admin language`: replies, log messages and the command list in
  Discord; ephemeral error replies for every kind of command error
- SQLite database for runtime data (migrations applied on start), `/admin bot backup`
- One-time import of data from the Python bot
- Console logging plus daily rotated log files, crash logs on panic, a warning in the log channels
  after an unexpected exit
- Graceful shutdown on SIGTERM / SIGINT, `/admin bot restart` and `/admin bot shutdown`

## Requirements

- A Discord application with a bot user ([Developer Portal](https://discord.com/developers/applications)).
  Enable **Server Members Intent** and **Message Content Intent** (Bot → Privileged Gateway Intents):
  the auto-role, `/admin roleall` and member logs need the first, the text of logged messages and AI need the
  second. Without them the bot cannot connect ("Disallowed intents").
- Invite the bot with the `bot` and `applications.commands` scopes and the permissions View Channels,
  Send Messages, Embed Links, Attach Files, Manage Roles (auto-role, `/admin roleall`, `/voice`; the bot's role
  must be above the roles it gives out), Manage Channels, Move Members and Connect (voice rooms), Speak (music).
- With AI configured, give the bot Read Message History (it reads the channel history).
- For music: [yt-dlp](https://github.com/yt-dlp/yt-dlp) and a JavaScript runtime it can use for
  YouTube (e.g. deno), e.g. `apk add yt-dlp deno` on Alpine or `pacman -S yt-dlp deno` on Arch. No ffmpeg is needed.
- To build from source: Rust (stable, 1.94+), a C compiler and `cmake` (libopus is built from source).

## Installation

Download the archive for your platform from [Releases](https://github.com/roman-petruzela/rpbot-rs/releases):

- `aarch64-unknown-linux-musl` – static binary for ARM64 Linux (Alpine, Raspberry Pi OS, any ARM64 distribution)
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

### Running as a service

For 24/7 operation run the bot as a service under its own user. The release archive contains the
needed files in `deploy/`. Layout: binary `/usr/local/bin/rpbot`, config `/etc/rpbot/config.toml`, secrets
`/etc/rpbot/rpbot.env`, data in `/var/lib/rpbot`, logs in `/var/log/rpbot`. Run as root, from the unpacked archive:

```bash
# user (Debian/Arch: useradd --system --home-dir /var/lib/rpbot --shell /usr/sbin/nologin rpbot)
addgroup -S rpbot && adduser -S -D -H -h /var/lib/rpbot -s /sbin/nologin -G rpbot rpbot   # Alpine

install -d -o rpbot -g rpbot /var/lib/rpbot /var/log/rpbot
install -d /etc/rpbot
install -m 755 rpbot /usr/local/bin/rpbot
install -m 644 -o rpbot config.example.toml /etc/rpbot/config.toml   # set logging.dir = "/var/log/rpbot"
install -m 600 -o rpbot deploy/rpbot.env.example /etc/rpbot/rpbot.env   # put DISCORD_TOKEN here
```

Then install the service for your init system.

systemd:

```bash
install -m 644 deploy/rpbot.service /etc/systemd/system/rpbot.service
systemctl daemon-reload && systemctl enable --now rpbot
```

OpenRC (Alpine, postmarketOS, Gentoo):

```bash
install -m 755 deploy/rpbot-supervise /usr/local/bin/rpbot-supervise
install -m 755 deploy/rpbot.openrc /etc/init.d/rpbot
rc-update add rpbot default && rc-service rpbot start
```

Exit codes: `/admin bot shutdown` exits with 0 and the bot stays stopped, `/admin bot restart` (75), errors and crashes
start it again after 5 s. OpenRC's `supervise-daemon` would restart after `/admin bot shutdown` too, which is why
`rpbot-supervise` exists.

A device that sleeps (phone, laptop) must not suspend, otherwise the bot loses its connection.
On postmarketOS disable the suspend / screen-off power management of the UI, or run a headless variant.

### Updating

On the machine, as root: `deploy/update.sh` (also `scripts/update.sh` in the repository) downloads the latest
release, verifies its checksum, replaces the binary (the old one stays as `rpbot.prev`) and restarts the
service. `--version vX.Y.Z` picks a release. From another computer, in a clone of the repository:

```bash
scripts/deploy.sh user@host                                # latest release (user needs sudo without password)
scripts/deploy.sh user@host --local aarch64-unknown-linux-musl  # build here and upload the binary
```

## Configuration

| File | Purpose |
|---|---|
| `.env` / environment | Secrets only: `DISCORD_TOKEN` and AI API keys. Never commit it. |
| `config.toml` | Static settings, read-only for the bot. Start from `config.example.toml`. |

- `RPBOT_CONFIG` – path to the config file (default `config.toml` in the working directory).
- `RUST_LOG` – overrides `logging.level`, e.g. `RUST_LOG=debug,serenity=warn`.
- `database.path` – SQLite database file (default `data/rpbot.db`), created on first start.
- `database.backup_dir` – where `/admin bot backup` writes snapshots (default `data/backups`).
- `discord.dev_guild_id` – register slash commands only in one server (instant updates, useful for testing).
  Without it commands are registered globally.
- `[ai]` – history window, auto-reply chance, rate limit, timeout and retries; `[ai.providers.<name>]` –
  `kind` (`gemini`, `anthropic`, `openai`), `model`, `fallback_models`, `api_key_env` (name of the
  environment variable with the key), optional `base_url` (e.g. `http://localhost:11434/v1` for Ollama),
  `temperature`, `max_output_tokens`. Without providers AI is off. See `config.example.toml`.
- `[music]` – `yt_dlp` (program), `yt_dlp_args` (extra arguments, e.g. cookies), `idle_disconnect_secs`
  (default 600), `alone_disconnect_secs` (default 60), `max_queue` (default 100) and `jumpscare_sound`
  (sound file for `/jumpscare`, not shipped with the bot; without it the command is unavailable).

## Commands

| Command | Description |
|---|---|
| `/ping` | Gateway and API latency |
| `/status` | Version, uptime, memory usage, latency, number of servers |
| `/admin bot backup` | Writes a database snapshot to `database.backup_dir` and replies with its name and size. The file is never sent to Discord (it holds data of every server). |
| `/admin log [kind] [channel] [remove]` | Sets the server's log channel (default: the current one). Without `kind` it is the general channel: it receives everything that has no channel of its own, plus admin actions, voice room events and start-up/crash notices. With `kind` (members, messages, voice, roles, commands, errors) that kind of event goes to its own channel: joins and leaves, deleted and edited messages (text of the last ~300 messages only, kept in memory), voice joins/leaves/moves, role changes, command usage, command errors. `remove: True` removes the channel again. |
| `/admin language <cs\|en>` | Language of the bot's replies and log messages on this server. Until it is chosen, the server's Discord locale decides (Czech for `cs`, English otherwise); servers that already used the bot keep Czech. Command names and descriptions in the `/` menu follow each user's own Discord client language. |
| `/admin channel add\|remove\|list` | Channel allowlist. When the list is not empty, commands other than admin ones only work in the listed channels. |
| `/admin embed [channel] [image]` | Opens a form (title, text, colour `#RRGGBB`) and posts an embed message, e.g. server rules. The image is uploaded with the message. |
| *Upravit embed* | Message context menu (right click → Apps). Edits an embed posted by the bot, keeping its image. |
| `/admin roleall <role>` | Gives a role to every member except bots. Needs Server Members Intent and Manage Roles. |
| `/admin autorole show\|set\|off` | Role every new member gets when joining the server. |
| `/admin voicerooms show\|set <channel> [name]\|off` | Temporary voice rooms. Joining the trigger channel creates a room next to it with the trigger channel's permissions and moves the member there; `{name}` in the name is the member's display name (default `Místnost {name}`). Empty rooms are deleted. |
| `/voice lock` | For the room owner (works in the room's own chat even when the channel allowlist is set): locks / unlocks the room for everyone else. |
| `/voice deny <member>` | For the room owner: denies / allows one member (a denied member in the room is disconnected). |
| `/pero` | Random size 1–30 cm. |
| `/mince` | Coin flip. |
| `/random [od] [do]` | Random number: 0–100 without arguments, 0–N with one, otherwise between the two (any order). |
| `/8ball <question>` | Magic 8-ball answer. Default answers come with the bot, more can be imported. |
| `/quote add <quote> [author]` | Saves a quote of this server; the author defaults to you. |
| `/quote random` | Random quote of this server. Replies repeating member text never ping anyone. |
| `/ai <question>` | Asks the AI; the recent messages of the channel are sent along as context. The bot also answers when mentioned or replied to. |
| `/admin ai status\|on\|off` | AI in this server (off by default), active provider and model, AI channels. |
| `/admin ai channel-add <channel> [odpovídání]\|channel-remove <channel>` | Channels where AI answers (empty list = all). `odpovídání`: *Jen na zmínku* (default), *Občas i bez zmínky* (unprompted with probability `ai.auto_reply_chance`) or *Na každou zprávu* (every message, still limited by `ai.min_interval_secs`). |
| `/admin bot provider [name]` | Switches the AI provider for every server (without a name lists the providers; the providers are the ones in `config.toml`). |
| `/play <track>` | Plays a URL (YouTube, SoundCloud, … anything yt-dlp knows) or the first YouTube search result in your voice channel, or adds it to the queue. |
| `/queue` | The track playing and the next ones. |
| `/nowplaying` | Current track, who added it, position, tracks left. |
| `/pause`, `/resume`, `/skip` | Control playback; only for members in the bot's voice channel. |
| `/stop` | Stops playback, clears the queue and leaves; only for members in the bot's voice channel. |
| `/jumpscare <member>` | Joins the member's voice channel, plays `music.jumpscare_sound` and leaves (not while music plays). |
| `/admin bot restart`, `/admin bot shutdown` | `restart` exits with code 75 so the service manager starts the bot again (any admin; a short outage for every server). `shutdown` exits with code 0 and the bot stays stopped until someone starts it on the host, so it only works for the bot owner. |

Everything that changes settings is under `/admin`, which needs the Administrator permission: Discord hides it from
other members, and the *Upravit embed* menu is hidden the same way. `/ping`, `/status`, `/voice`, `/ai`, the music
and the fun commands are for everyone. The `/admin bot` commands (`restart`, `backup`, `provider`) affect every server the
bot is in, so give the Administrator permission only to people you trust; `/admin bot shutdown` additionally only
works for the bot owner.
Replies to admin commands are only visible to the person who used them.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Stopped on purpose (SIGTERM / SIGINT, `/admin bot shutdown`) – do not restart |
| 75 | `/admin bot restart` – start again |
| 1 | Fatal error (e.g. invalid token, lost gateway) – start again |

## Database

All data changed by commands at runtime lives in SQLite (`database.path`). Migrations are embedded in the
binary and applied automatically on start; there is nothing to run by hand when upgrading.

- Back up with `/admin bot backup` (consistent snapshot while the bot runs). Do not copy `rpbot.db` alone while the
  bot is running – recent changes may still be in `rpbot.db-wal`.
- To restore, stop the bot and replace `rpbot.db` with a backup file (delete `rpbot.db-wal` and `rpbot.db-shm`).

### Importing data from the Python bot

Run once, with the bot stopped, for the server the old bot was used in:

```bash
./rpbot import-legacy --guild <GUILD_ID> --from /path/to/rpbot-py
```

It reads `config.json` (log channel, auto-role, voice trigger, voice room name, channel allowlist),
`sources/text/quotes.txt` (`text - author` per line) and `sources/text/8ball.txt`. Missing files are skipped; invalid values abort the import without writing
anything. Running it again adds nothing that is already there.

## Logs

- `logs/rpbot.YYYY-MM-DD.log` – daily rotated, the last `logging.keep_days` files are kept.
- `logs/crash-<timestamp>.log` – written on every panic with message, location and backtrace.
- `logs/rpbot.running` – exists while the bot runs. If it is still there on start, the previous run ended
  unexpectedly (crash, kill, power loss) and the bot says so in every log channel (crash log names only).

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
