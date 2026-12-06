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
- [x] sqlx 0.9 (`runtime-tokio`, `sqlite-bundled`, `macros`, `migrate`, `chrono`; `rust-version` → 1.94),
      WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout` 5 s, pool max 4, migrace při startu
      (`sqlx::migrate!()`), `pool.close()` při shutdownu, `.sqlx/` offline data, CI `SQLX_OFFLINE=true`
- [x] Config `[database] path = "data/rpbot.db"`, zálohy `data/backups/`, `/data` v `.gitignore`
- [x] Schéma (migrace 0001): `guild_settings` (guild_id PK; log kanál, auto-role, voice trigger,
      šablona názvu voice, rules_text/invite_url/embed_color), `allowed_channels` (guild_id, channel_id),
      `quotes` (per guild: text, author, added_by, created_at), `eight_ball_answers` (**společné**, text UNIQUE).
      Discord ID jako INTEGER (i64). AI tabulky → Fáze 5, fronta hudby → Fáze 6 (vlastní migrace).
- [x] Vrstva repozitářů (`db/`): volné funkce s `impl SqliteExecutor`; jen funkce, které mají
      uživatele (import, backup) – čtecí přibudou s příkazy ve fázích 2–4 (kvůli `clippy -D warnings`)
- [x] `/backup` (VACUUM INTO) – **jen owner bota** (`owners_only`), soubor zůstane na disku, odpověď
      ephemeral s názvem a velikostí (neposílat do Discordu – obsahuje data všech serverů)
- [x] Jednorázový import: `rpbot import-legacy --guild <ID> --from ../rpbot-py` (ruční parsování args,
      offline, jedna transakce, idempotentní) – `quotes.txt` (`text - autor`), `8ball.txt`, `content.json`,
      `config.json` (log kanál, auto-role, voice trigger, šablona, allowlist)
 
## Fáze 2 – Core + admin → v0.3.0
- [x] Zobecnění (bot není jen pro jeden server), licence PolyForm Noncommercial 1.0.0
- [x] Kontrola oprávnění (admin: `default_member_permissions` + `required_permissions`), globální
      error handler s českými ephemeral odpověďmi pro všechny `FrameworkError`
- [x] Discord log kanál per server (`/log`) + použití příkazů, chyby, admin akce; smazaný kanál se zapomene
- [x] Allowlist kanálů (`/channel add|remove|list`), admin příkazy a DM výjimkou
- [x] ~~`/pravidla`~~ → obecný `/embed` (modal, obrázek jako příloha) + kontextové menu „Upravit embed“;
      migrace 0002 smazala `rules_text`/`invite_url`/`embed_color`, import už nečte `content.json`
- [x] `/roleall` (HTTP stránkování členů, potřebuje Server Members Intent v portálu)
- [x] `/restart`, `/shutdown` – jen owner; exit kód 75 = restart, 0 = stop
- [x] Upozornění do log kanálu po startu po neočekávaném ukončení (značka `logs/rpbot.running`)
 
## Fáze 3 – Auto-role + voice → v0.4.0
- [x] Auto-role pro nové členy (`/autorole show|set|off`, intent `GUILD_MEMBERS` vždy zapnutý)
- [x] Dočasné voice místnosti (`/voicerooms`, migrace 0003 `temp_voice_channels`, oprávnění podle
      trigger kanálu, mazání prázdných, úklid při `GuildCreate`)
- [x] `/voice lock`, `/voice deny` (jen dočasné místnosti, vlastník nebo Manage Channels; deny odpojí)
 
## Fáze 4 – Fun → v0.5.0
- [x] `/pero`, `/mince`, `/random`, `/8ball` (migrace 0004 = výchozí odpovědi), `/quote add|random`;
      odpovědi s textem od členů nikoho nepingnou
- [x] ~~`/gragas_jumpscare`~~ → celý přesunut do fáze 6 (bez songbirdu by to byl prázdný stub)
 
## Fáze 5 – AI → v0.6.0
- [x] Migrace 0005: `ai_enabled` per guild, `ai_channels` (s `auto_reply`), `bot_settings.ai_provider`
- [x] Trait `AiProvider` + Gemini, Anthropic, OpenAI-compatible (reqwest 0.12 sdílený se serenity)
- [x] Config providerů a modelů, fallback modely, timeouty, retry na přechodné chyby (podle HTTP statusu)
- [x] Prompt s historií kanálu (okno hodin + limit zpráv), systémový prompt
- [x] Reakce na zmínku / reply / auto-reply s pravděpodobností, rate limit na kanál (slot před voláním)
- [x] Dlouhé odpovědi dělené na více zpráv (na hranici řádku/slova), nikoho nepingnou
- [x] ~~`/ai status|on|off|provider|channel add|remove`, `/ai ask`~~ → `/ai <otázka>` pro všechny +
      `/aiconfig status|on|off|channel add|remove|provider` (admin, `provider` jen owner, globální);
      Message Content intent jen s nakonfigurovaným providerem
 
## Fáze 6 – Hudba → v0.7.0
- [x] **Ověřeno: songbird 0.6 podporuje DAVE** (crate `davey`, čistý Rust, součást driveru); libopus
      se staví ze zdrojáků (`opus2/bundled`, v CI `cmake`), bez ffmpeg (symphonia + Opus passthrough)
- [x] songbird + yt-dlp, `/play` (URL nebo hledání), `/queue`, `/nowplaying`, `/pause`, `/resume`,
      `/skip`, `/stop`; ovládání jen z kanálu bota
- [x] Persistence fronty v DB (migrace 0006 `music_queue`, `music_sessions`), obnova po restartu
      (když jsou v kanálu lidi); při vypnutí bot opustí voice
- [x] Odpojení při prázdném kanálu / nečinnosti (`idle_disconnect_secs`, `alone_disconnect_secs`)
- [x] `/gragas_jumpscare` (zvuk z `music.jumpscare_sound`, není v repu; odmítne, když hraje hudba)

## Fáze 7 – Deploy → v0.8.0
- [x] Service soubory pro OpenRC i systemd (vlastní uživatel `rpbot`, automatický restart, data v
      `/var/lib/rpbot`, logy v `/var/log/rpbot`)
- [x] Exit kódy: 0 = nerestartovat, 75 (`/restart`) a 1 = restartovat. systemd `Restart=on-failure`;
      OpenRC `supervise-daemon` restartuje i po 0 → služba spouští wrapper `rpbot-supervise` (smyčka podle exit kódu)
- [x] `scripts/deploy.sh` (z PC přes ssh) a `scripts/update.sh` (na telefonu stáhne poslední release)
- [x] Návod v README: instalace jako služba na obecném Linuxu (systemd i OpenRC), poznámka o suspendu
 
## Fáze 8 – Bugfixing → v0.9.0
- [x] `/voice lock|deny` nefungovalo v chatu voice místnosti (allowlist kanálů) → kategorie `room` je vyjmuta
- [x] `/aiconfig channel add`: režim odpovídání jen na zmínku / občas / na každou zprávu (migrace 0007)
- [x] Hudba: YouTube stream vracel 403 (URL se aktivuje až 2–4 s po vytvoření) → `RetryYtdl` zkusí znovu
- [x] `/gragas_jumpscare` přejmenováno na `/jumpscare`
- [x] Další chyby z testování (žádné další nenalezeny)

## Fáze 9 – Parita a 1.0.0 → v1.0.0
- [x] Projít všechny cogs Python bota a ověřit, že nic nechybí (vědomě vynecháno: ladicí `!join` –
      `/play` se připojí sám, `!music` – stav hudby ukazují `/nowplaying` a `/queue`, `!test` – `/ping`)
- [x] Revize chyb a výkonu: v produkčním kódu žádný `unwrap`/`expect`/`panic!`, jen nutné intents
      (`MESSAGE_CONTENT` jen s AI), `config.example.toml` odpovídá `src/config.rs`
- [x] Změřit paměť (RSS) na telefonu a případně omezit cache
- [x] Revize dokumentace (README, ARCHITECTURE): příkazy, config a reply mode sedí s kódem
- [x] Release **v1.0.0**

## Fáze 10 – Jazyk po serverech → v1.1.0
- [x] `/language` (cs/en) per server, uložené v DB (migrace 0008); výchozí podle `preferred_locale` serveru
- [x] Překladové soubory `locales/cs.toml`, `locales/en.toml`, klíče + `{placeholders}`, test shody klíčů
- [x] Všechny odpovědi, chyby, texty do log kanálu a AI promptu přes překlad; popisy příkazů lokalizované pro Discord klienty (`locales/commands.en.toml`)

## Fáze 11 – Rozdělené logy → v1.2.0
- [x] `/log [typ] [kanál] [vypnout]` (typy: členové, zprávy, voice, role, příkazy, chyby); jeden příkaz, ne desítky
- [x] Události: připojení/odpojení člena, úprava/smazání zprávy, voice join/leave/move, vytvoření/změna/smazání role, použití příkazu
- [x] Omezená cache zpráv (stovky) kvůli textu smazaných zpráv; migrace pro kanály podle typu

## Fáze 12 – Příkazy správce pod `/admin` → v1.3.0
- [ ] Jeden kořen `/admin` (oprávnění nastavené jednou na kořeni) se skupinami `voicerooms`, `autorole`, `channel`, `log`, `ai`, příkazy `roleall`, `language`, `embed`; `/aiconfig` se zploští (max. 3 úrovně)
- [ ] Příkazy majitele bota (`restart`, `shutdown`, `backup`, `ai provider`) zůstávají s kontrolou majitele; dořešit viditelnost (jen na serveru majitele)
- [ ] Kontextové menu `Upravit embed` zůstává samostatně (Discord ho do skupin nepustí)
- [ ] Nekompatibilní změna názvů příkazů, vydává se přesto jako minor (rozhodnutí majitele); README, lokalizace příkazů a dokumentace

## Fáze 13 – Paměť AI → v1.4.0
- [ ] Tabulka faktů per server + uživatel; AI sama vybírá fakta z rozhovorů a přidává je do promptu
- [ ] Paměť uživatele se maže po odchodu ze serveru; `/ai zapomeň` pro vlastní data
