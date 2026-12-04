# Architecture

rpbot-rs is a single async Rust process (tokio) that connects to the Discord gateway via
serenity and handles slash commands via poise. Target platform: a phone running postmarketOS
(aarch64, musl), managed by a service manager (OpenRC / systemd).

## Modules

| Module | Responsibility |
|---|---|
| `main.rs` | Startup order, owns the log flush guard, maps fatal errors to a non-zero exit code |
| `config.rs` | `config.toml` structs (serde, unknown keys rejected), path resolution, `DISCORD_TOKEN` validation |
| `logging.rs` | tracing subscriber: console + daily rotated files, filter from `RUST_LOG` or config |
| `panic.rs` | Panic hook writing `crash-<timestamp>.log` synchronously |
| `bot.rs` | poise framework, shared `Data`, command registration, global error handler, signal handling |
| `commands/` | Slash commands grouped by feature (`core`: `/ping`, `/status`) |

Planned (see `PLAN.md`): `db/` (sqlx + SQLite repositories, the only place with SQL),
`ai/` (`AiProvider` trait with Gemini, Anthropic, OpenAI-compatible), `music/` (songbird + yt-dlp).

## Configuration and data

| What | Where | Who writes it |
|---|---|---|
| Secrets (`DISCORD_TOKEN`, API keys) | environment / `.env` | operator |
| Static settings | `config.toml` (`RPBOT_CONFIG` overrides path) | operator; the bot only reads it |
| Runtime state (per-guild settings, quotes, AI settings, music queue) | SQLite (from phase 1) | bot, via `db/` |
| Logs | `logging.dir` (`logs/` by default) | bot |

Runtime state is never stored in JSON files: the Python bot rewrote `config.json` at runtime,
which is not crash-safe and cannot hold per-guild data.

## Startup

1. Load `.env` if present (missing is fine, malformed is an error).
2. Load and validate `config.toml`, read `DISCORD_TOKEN`. Errors here exit immediately with a clear message.
3. Initialise logging, then install the panic hook.
4. Build the poise framework and connect to the gateway with minimal intents (`GUILDS` for now;
   later phases add only what they need).
5. On the first `Ready` event poise runs `setup`: registers slash commands (in `dev_guild_id`
   or globally) and creates `Data`. If registration fails, the bot shuts down with an error –
   otherwise poise would silently ignore every event.

## Command flow

Discord interaction → serenity gateway event → poise finds the command → command function gets
`Context` (with `Data`) → replies. Commands return `Result`; errors go to the single `on_error`
handler in `bot.rs`, which logs them and sends the user an ephemeral message.

## Shutdown and failures

- **SIGTERM / SIGINT**: a background task waits for the signal and calls `shard_manager.shutdown_all()`;
  `client.start()` then returns, `main` ends and dropping the log guard flushes the log file.
  Later phases hook voice disconnect and state saving in here.
- **Panic in a command**: `panic = "unwind"` plus poise's panic handling keeps the bot running;
  the panic hook still writes a crash log.
- **Fatal error / process crash**: the process exits non-zero; the service manager restarts it.
  Restart from a command is done the same way (exit, let the service manager start it again)
  instead of the Python bot's `os.execv`.

## Build and release

- Release profile: `opt-level = 3`, fat LTO, `codegen-units = 1`, stripped, `panic = "unwind"`;
  mimalloc as the global allocator.
- CI (`.github/workflows/ci.yml`): fmt, clippy `-D warnings`, tests on PRs and pushes to `main`.
- Release (`.github/workflows/release.yml`), triggered by a `v*` tag:
  `x86_64-unknown-linux-gnu` on an Ubuntu runner, `aarch64-unknown-linux-musl` natively on an ARM
  runner inside Alpine (static binary). Release notes come from git-cliff (`cliff.toml`).

## Key decisions

| Decision | Why | Alternatives |
|---|---|---|
| Slash commands only | Validated arguments, ephemeral replies, no Message Content intent needed for commands | Prefix commands (Python bot) |
| `anyhow` for command errors | One error type, context chains in logs; user messages are written explicitly | Custom error enum (may come with the DB layer) |
| `chrono` for time | Already pulled in by poise | `time` (would be a duplicate) |
| Memory from `/proc/self/status` | No extra dependency, target is always Linux | `sysinfo` crate |
| Native ARM build in Alpine | Real musl toolchain, static binary, no cross-compilation setup | `cross`, `cargo-zigbuild` |
