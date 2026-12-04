# CLAUDE.md – pravidla pro práci na rpbot-rs
 
Tento soubor čti na začátku každé session. Platí vždy, i když to v promptu nezazní.
 
## O projektu
 
`rpbot-rs` je přepis Discord bota `rpbot` (Python, discord.py) do Rustu.
Cílem verze **1.0.0** je funkční parita se starým botem (viz `PLAN.md`).
Bot poběží 24/7 na telefonu s **postmarketOS (Alpine, aarch64, musl)**,
proto je důraz na nízkou spotřebu paměti/CPU, statickou binárku a odolnost proti pádům.
 
Starý Python bot (referenční implementace) je ve složce `../rpbot-py`.
Při každé fázi si nejdřív přečti odpovídající cog a zachovej chování,
pokud se se mnou nedomluvíme jinak. Nekopíruj slepě – kde je Python řešení
špatné (stav v JSON, prefix příkazy, chybějící ošetření chyb), udělej to správně a vysvětli proč.
 
## Komunikace se mnou
 
- Se mnou mluv **česky**. Kód, komentáře, commit zprávy, README a dokumentace v repu jsou **anglicky**.
- Kód psát nepotřebuji umět, ale chci **rozumět systému a architektuře**. Proto:
  - **Na začátku každé fáze** mi vysvětli plán: jaké moduly vzniknou, jak spolu komunikují,
    jak tečou data, jaká rozhodnutí děláš a **proč** (a jaké byly alternativy).
    Pak **počkej na moje OK**, než začneš psát kód.
  - **Na konci každé fáze** mi shrň, co vzniklo a jak to funguje – jako bys to vysvětloval
    novému členovi týmu. Ne řádek po řádku, ale koncepty (např. „proč je AI provider trait",
    „jak funguje migrace DB", „co se stane, když bot spadne").
  - Udržuj `docs/ARCHITECTURE.md` (anglicky) aktuální – přehled modulů, datových toků a klíčových rozhodnutí.
- Když narazíš na rozhodnutí, které jde více směry a má dopad na architekturu, zeptej se mě.
 
## Git a GitHub – ZÁSADNÍ PRAVIDLO
 
**Nikdy sám nespouštěj příkazy `git` ani `gh`, které cokoliv mění.**
To zahrnuje: `commit`, `add`, `push`, `pull`, `merge`, `rebase`, `tag`, `switch`, `checkout`,
`branch`, `stash`, `reset`, `gh pr …`, `gh release …`, `gh repo …` a podobné.
 
- Smíš spouštět jen čtecí příkazy: `git status`, `git diff`, `git log`, `git show`.
- Všechny ostatní příkazy mi **pošli v bloku kódu** a **počkej**, až napíšu, že jsem je spustil.
  Teprve pak pokračuj.
- Před každým commitem spusť `cargo fmt`, `cargo clippy --all-targets -- -D warnings` a `cargo test`.
  Commit navrhuj, jen když vše projde.
- Commity rozděl do **malých logických celků** (ne jeden obří commit za celou fázi).
  Ke každému napiš přesné `git add <soubory>` a `git commit -m "..."`.
 
### Conventional Commits
 
Formát: `typ(scope): popis` anglicky, malými písmeny, rozkazovací způsob.
Typy: `feat`, `fix`, `refactor`, `perf`, `docs`, `test`, `build`, `ci`, `chore`.
Scope = modul (`ai`, `music`, `voice`, `admin`, `db`, `logging`, `config`, …).
Příklad: `feat(voice): add temporary voice rooms`.
 
### Workflow jedné fáze
 
1. **Start fáze** – pošli mi:
```bash
git switch main && git pull
git switch -c feat/NN-nazev-faze
```
2. **Práce** – vysvětlení plánu → moje OK → kód → průběžně návrhy commitů (vždy počkej).
3. **Konec fáze / release** (každá dokončená fáze = nová verze):
   1. Ty upravíš verzi v `Cargo.toml` a vygeneruješ changelog:
      `git cliff --tag vX.Y.Z -o CHANGELOG.md`
   2. Pošleš mi:
```bash
git add Cargo.toml Cargo.lock CHANGELOG.md
git commit -m "chore: update version to vX.Y.Z"
git push -u origin feat/NN-nazev-faze
gh pr create --fill --base main
```
   3. Po zelené CI:
```bash
gh pr merge --rebase --delete-branch
git switch main && git pull
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin vX.Y.Z
```
   4. Push tagu spustí GitHub Action, která sestaví binárky a vytvoří GitHub Release.
   - Merge **vždy `--rebase`** (ne squash), aby zůstaly jednotlivé conventional commity pro git-cliff.
 
### Verzování (SemVer)
 
- `0.x.y` až do parity s Python botem. Dokončená fáze = minor (`0.2.0`), oprava = patch (`0.2.1`).
- Parita s Python botem = **`1.0.0`**.
- Po 1.0.0: nová funkce = minor, oprava = patch, nekompatibilní změna configu/DB/příkazů = major.
 
## Technická pravidla
 
### Stack
- `serenity` + `poise` – **pouze slash commands** (žádné prefix příkazy).
- `tokio`, `reqwest` (rustls, bez OpenSSL), `sqlx` (SQLite), `songbird` + `symphonia`,
  `serde`, `toml`, `dotenvy`, `anyhow`, `thiserror`, `tracing`, `tracing-subscriber`,
  `tracing-appender`, `mimalloc`, `rand`, čas přes `chrono` nebo `time` (vyber jeden).
- Závislosti přidávej přes `cargo add`, ať jsou aktuální a kompatibilní. Novou závislost mimo
  tento seznam mi nejdřív zdůvodni. Minimalizuj default features.
 
### Konfigurace a data
- `.env` – jen secrets (`DISCORD_TOKEN`, API klíče AI providerů). Nikdy necommitovat.
- `config.toml` – statické nastavení, bot ho **jen čte**. V repu je `config.example.toml`,
  skutečný `config.toml` je v `.gitignore`.
- **SQLite přes sqlx** – vše, co se mění příkazy za běhu (nastavení serveru, kanály, quotes,
  AI nastavení, aktivní AI provider, fronta hudby). Data klíčovaná podle `guild_id`.
  - Migrace ve `migrations/`, aplikují se automaticky při startu.
  - WAL režim, `foreign_keys = ON`.
  - Dotazy přes kompilačně kontrolovaná makra (`query!`/`query_as!`), offline režim
    (`cargo sqlx prepare`, složka `.sqlx/` je v gitu, aby CI buildilo bez DB).
  - Přístup k DB jen přes vrstvu repozitářů (`db/` modul), ne SQL roztroušené po příkazech.
- Nikdy neukládej runtime stav do JSON souborů.
 
### Logování a pády
- `tracing` s výstupem do konzole a do souborů s denní rotací (`logs/rpbot.YYYY-MM-DD.log`),
  držet posledních N dní (nastavitelné v configu). Úroveň přes config i `RUST_LOG`.
- Chyby a důležité události i do Discord log kanálu (nastavitelný příkazem).
- **Panic hook**: synchronně (bez bufferu) zapíše zprávu, místo a backtrace do
  `logs/crash-<timestamp>.log` a do tracing logu.
- **Graceful shutdown** na SIGTERM/SIGINT: uložit stav, odpojit voice, flushnout logy.
- Po startu po pádu (existuje novější crash log) napsat upozornění do log kanálu.
- Žádné `unwrap()`/`expect()` v produkčním kódu mimo start, kde je pád žádoucí.
  Chyby příkazů musí uživateli vrátit srozumitelnou (ephemeral) odpověď, ne shodit bota.
 
### Výkon (cíl: telefon, aarch64-unknown-linux-musl)
- Release profil: `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `strip = true`,
  `panic = "unwind"` (pád jednoho příkazu nesmí shodit celého bota).
- `mimalloc` jako globální alokátor.
- Jen nutné gateway intents, omezená serenity cache.
- Žádné blokující operace v async kódu (případně `spawn_blocking`).
 
### AI
- Trait `AiProvider` + implementace: **Gemini**, **Anthropic**, **OpenAI-compatible**
  (pokryje OpenAI, OpenRouter, Ollama, llama.cpp…). Providery a modely v `config.toml`,
  aktivní provider přepínatelný příkazem a uložený v DB. Fallback modely, rate limit, historie kanálu.
 
### Kvalita
- `cargo fmt`, `cargo clippy -D warnings`, `cargo test` musí projít.
- Unit testy pro čistou logiku (parsování, rate limit, fronta, AI prompt builder…).
- Moduly organizované podle funkcí (`commands/admin`, `commands/music`, `ai/`, `db/`, …).
 
## Soubory, které udržuješ
 
- `PLAN.md` – po dokončení úkolu ho odškrtni, ať další session ví, kde jsme.
- `docs/ARCHITECTURE.md` – architektura.
- `README.md` – instalace, konfigurace, příkazy, deploy (anglicky).
- `CHANGELOG.md` – generuje git-cliff, ručně neupravovat.
