# Changelog

All notable changes to this project are documented in this file.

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

