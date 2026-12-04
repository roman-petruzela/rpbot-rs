# PLAN.md – rpbot-rs
 
Každá fáze = vlastní větev `feat/NN-…` → PR → release. Odškrtávej `[x]` průběžně.
Referenční implementace: `../rpbot-py` (cogs: admin, auto, fun, voice, ai, music).
 
## Fáze 0 – Kostra projektu → v0.1.0
- [x] `cargo new`, struktura modulů, `.gitignore`, `LICENSE` (MIT), README kostra
- [x] `config.example.toml` + načítání configu (serde/toml), `.env` (dotenvy)
- [x] Logování: konzole + rotující soubory, úroveň z configu / `RUST_LOG`
- [x] Panic hook → `logs/crash-<timestamp>.log`
- [x] Graceful shutdown (SIGTERM/SIGINT)
- [x] mimalloc, release profil v `Cargo.toml`
- [x] serenity + poise, připojení bota, registrace slash commands
- [x] `/ping`, `/status` (verze, uptime, paměť, latence)
- [x] CI: `.github/workflows/ci.yml` (fmt, clippy, test) na PR a push do main
- [x] Release: `.github/workflows/release.yml` – na tag `v*` build pro
      `aarch64-unknown-linux-musl` (ARM runner + Alpine kontejner) a `x86_64-unknown-linux-gnu`,
      GitHub Release s changelogem a binárkami
- [x] `cliff.toml` (git-cliff, conventional commits)
- [x] `docs/ARCHITECTURE.md` první verze
 
## Fáze 1 – Databáze → v0.2.0
- [ ] sqlx + SQLite, WAL, migrace při startu, `.sqlx/` offline data
- [ ] Schéma: nastavení serveru (log kanál, auto-role, voice trigger, název voice místností,
      povolené kanály), quotes, 8ball odpovědi, AI nastavení, aktivní AI provider, fronta hudby
- [ ] Vrstva repozitářů (`db/`)
- [ ] `/backup` (VACUUM INTO) – jen admin
- [ ] Jednorázový import dat ze starého bota (`sources/text/quotes.txt`, `8ball.txt`, `content.json`)
 
## Fáze 2 – Core + admin → v0.3.0
- [ ] Kontrola oprávnění (admin), globální error handler s ephemeral odpověďmi
- [ ] Discord log kanál (`/log`) + logování událostí a chyb tam
- [ ] Allowlist kanálů (`/channel add|remove|list`)
- [ ] `/pravidla` (obsah z DB, obrázek z `assets/`)
- [ ] `/roleall`
- [ ] `/restart`, `/shutdown` (restart = ukončení s kódem, restart zajistí service manager)
- [ ] Upozornění do log kanálu po startu po pádu
 
## Fáze 3 – Auto-role + voice → v0.4.0
- [ ] Auto-role pro nové členy (`/autorole`)
- [ ] Dočasné voice místnosti (trigger kanál, šablona názvu, mazání prázdných, úklid po restartu)
- [ ] `/voice lock`, `/voice deny`
 
## Fáze 4 – Fun → v0.5.0
- [ ] `/pero`, `/mince`, `/random`, `/8ball`, `/quote add|random`
- [ ] `/gragas_jumpscare` (připravit, zvuk dokončit ve fázi 6)
 
## Fáze 5 – AI → v0.6.0
- [ ] Trait `AiProvider` + Gemini, Anthropic, OpenAI-compatible
- [ ] Config providerů a modelů, fallback modely, timeouty, retry na přechodné chyby
- [ ] Prompt s historií kanálu (okno hodin + limit zpráv), systémový prompt
- [ ] Reakce na zmínku / reply / auto-reply s pravděpodobností, rate limit na kanál
- [ ] Dlouhé odpovědi dělené na více zpráv
- [ ] `/ai status|on|off|provider|channel add|remove`, `/ai ask`
 
## Fáze 6 – Hudba → v0.7.0
- [ ] **Nejdřív ověřit, že songbird podporuje Discord DAVE (E2EE voice, povinné od 03/2026).**
      Pokud ne, navrhnout řešení (např. crate `davey`) a probrat se mnou.
- [ ] songbird + yt-dlp, `/play`, `/queue`, `/nowplaying`, `/pause`, `/resume`, `/skip`, `/stop`
- [ ] Persistence fronty v DB, obnova po restartu
- [ ] Odpojení při prázdném kanálu / nečinnosti
- [ ] Dokončit `/gragas_jumpscare`
 
## Fáze 7 – Deploy → v0.8.0
- [ ] Service soubory pro OpenRC i systemd (vlastní uživatel `rpbot`, automatický restart, data v
      `/var/lib/rpbot`, logy v `/var/log/rpbot`)
- [ ] `scripts/deploy.sh` (z PC přes ssh) a `scripts/update.sh` (na telefonu stáhne poslední release)
- [ ] Návod v README: instalace na postmarketOS (`apk add yt-dlp ffmpeg opus`, vypnutí suspendu)
 
## Fáze 8 – Parita a 1.0.0 → v1.0.0
- [ ] Projít všechny cogs Python bota a ověřit, že nic nechybí
- [ ] Revize chyb, logů, výkonu (paměť na telefonu), dokumentace
- [ ] Release **v1.0.0**
