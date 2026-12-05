# Changelog

All notable changes to this project are documented in this file.

## [0.7.0] - 2026-12-05

### Features

- **music:** Add /play, /queue, /nowplaying, /pause, /resume, /skip, /stop
- **music:** Disconnect when idle or alone, resume queue after restart
- **fun:** Add /gragas_jumpscare

### Documentation

- Document music

### Build

- **music:** Add songbird with bundled opus

## [0.6.0] - 2026-12-04

### Features

- **ai:** Add gemini, anthropic and openai providers with /ai
- **ai:** Add /aiconfig with per-server switch, channels and provider
- **ai:** Reply to mentions, replies and auto-reply channels

### Documentation

- Document ai

## [0.5.0] - 2026-12-04

### Features

- **fun:** Add /pero, /mince and /random
- **fun:** Add /8ball with default answers
- **fun:** Add /quote add and /quote random

### Documentation

- Document fun commands

## [0.4.0] - 2026-12-04

### Features

- **autorole:** Give new members a role
- **voice:** Add temporary voice rooms
- **voice:** Add /voice lock and /voice deny

### Documentation

- Document auto-role and temporary voice rooms

## [0.3.0] - 2026-12-04

### Features

- **bot:** Reply in czech to every framework error
- **logging:** Add discord log channel and /log
- **admin:** Add channel allowlist
- **admin:** Add /embed and edit embed context menu
- **admin:** Add /roleall
- **admin:** Add /restart and /shutdown
- **bot:** Notify log channels after an unclean exit

### Refactor

- **db:** Drop rules columns

### Documentation

- Describe the bot as general purpose
- Document core and admin commands

### Miscellaneous

- License under polyform noncommercial 1.0.0

## [0.2.0] - 2026-12-04

### Features

- **db:** Connect pool on startup and close on shutdown
- **db:** Add backup command
- **db:** Add repositories and import data from the python bot

### Documentation

- Fix project description
- Document database layer

### Build

- **db:** Add sqlx with sqlite and initial migration

### CI

- Build with sqlx offline data

## [0.1.0] - 2026-12-04

### Features

- **config:** Load config.toml and .env
- **logging:** Add console and daily rotating file logs
- **logging:** Write crash logs from panic hook
- **core:** Connect bot with poise, add ping and status commands

### Documentation

- Add project plan and contributor guidelines
- Add readme, architecture overview and git-cliff config

### Build

- Initialize cargo project with release profile

### CI

- Add check and release workflows

