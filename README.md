# MEMFORGE

**Cross-platform memory dumper with a professional TUI and an informal command language.**

Windows - Linux - macOS - Rust + Ratatui + Crossterm.

- Developer: **[@uf0rs](https://t.me/uf0rs)**
- Telegram channel: **[@HSIIHprime](https://t.me/HSIIHprime)**
- [uf0rs.studio](https://uf0rs.studio/) - [github.com/uf0rs](https://github.com/uf0rs)

---

## What it does

| Area | Details |
|---|---|
| **Dumper** | Streams readable memory regions of any process into a self-describing `.mfdp` container with a SHA-256 footer. Region filters (`all / private / exec / rw / image`), progress bar, zero-fill of guarded pages, integrity verification. |
| **TUI** | Dark professional interface: dashboard with live gauges, process table with filter, memory map, dumper with progress, pattern hunt, dump analysis, DSL console, journal + history, settings, about. Hotkeys on every screen, toasts, spinner animation, full mouse support (clicks + hover highlighting + wheel scrolling). |
| **DSL** | Informal command language in English and Russian - `grab`, `hunt`, `sniff`, `twin`, `кто я`, `найди me 48 8B ??`. |
| **Analysis** | Entropy (global + per region), byte histogram, printable strings, per-region SHA-256, footer verification, export to JSON/CSV/Markdown. |
| **Compare** | Region-by-region diff of two dumps by virtual address: same / modified / only-A / only-B, entropy delta, export. |
| **Search** | Hex + wildcard patterns (`48 8B ?? 40`, `488B??40`) and quoted ASCII, over live process memory, `.mfdp` dumps or raw files. Chunked scanning with boundary-safe overlap. |
| **Integrity** | SHA-256 of any file; MFDP footer verification. |
| **i18n** | Russian / English / French - first-run picker, live switch in Settings or via `lang fr`. |
| **Elevation** | Detects admin/root at startup, explains what is unavailable without it and offers to relaunch elevated (UAC / pkexec / sudo). |
| **Extras** | Persistent config, session log files, operation history, system info, export, error handling. |

## Build

```powershell
cargo build --release          # binary: target\release\memforge.exe
cargo test                     # unit + TUI render + mouse tests
memforge smoke                 # 22-step self test (no TUI needed)
```

Linux/macOS: same commands. The platform layer (`src/platform/`) isolates
Windows (`OpenProcess`/`ReadProcessMemory`/`VirtualQueryEx` FFI), Linux
(`/proc/<pid>/mem`, `/proc/<pid>/maps`) and macOS (Mach `task_for_pid`).

## Usage

```text
memforge                 # start the TUI (asks for elevation)
memforge --no-admin-prompt
memforge --lang ru

memforge list --filter chrome
memforge info
memforge dump 1234 --regions exec --out app.mfdp
memforge analyze app.mfdp --export json
memforge compare a.mfdp b.mfdp
memforge search "48 8B ?? 40" --pid 1234
memforge hash app.mfdp
memforge dsl "схвати 1234 regions exec -> \"x.mfdp\""
memforge smoke
```

### Hotkeys (TUI)

```text
Tab / BackTab    next / previous screen        F1...F9   jump to screen
?                help overlay                  q         quit
Up / Down        navigate                      Left / Right  change field/filter
e or /           edit the active field         Enter     run the primary action
Esc              stop editing
```

Mouse: click tabs, buttons and rows (double-click a process to make it the
dump target), the wheel scrolls lists and the help overlay.
Screen-specific keys are shown in the hint bar at the bottom of every screen.

## The DSL (informal language)

Type it in the **Console** screen or through `memforge dsl "..."`:

```text
help / помощь                       кто я / who am i
покажи процессы / list procs        sys / система
где 1234 / where 1234               lang fr
схвати 1234 regions exec -> "x.mfdp"
grab me regions private -> "self.mfdp"
peek me @ 0x7ff60000 len 64
найди me 48 8B ?? 40
hunt file:x.mfdp "password"
sniff x.mfdp / обнюхай x.mfdp
twin a.mfdp vs b.mfdp / сравни a.mfdp и b.mfdp
hash x.mfdp / хэш x.mfdp
export analysis report.json as json
forget / забудь                      очисти / clear
```

`me` = this process - `->` = where to save - `vs` = compare -
filters: `all, private, exec, rw, image` (все, приват, код, запись, образ) -
patterns: `48 8B ?? 40`, `488B??40`, `"ascii string"`.

## Dump format - MFDP v1

```text
magic "MFDP" | version u32 | pid u32 | timestamp u64 | name
region_count u32 | regions x { vaddr u64, size u64, protect u32, flags u32 }
data (concatenated region contents) | sha256 (32 bytes over everything above)
```

Virtual addresses are preserved, so dumps can be compared against each other
and analysed without the original process.

## Project layout

```text
src/
|- main.rs        entry: clap, first-run language, elevation, TUI loop
|- app.rs         application state, keyboard/mouse handling, workers
|- dsl.rs         the informal language: tokenizer, aliases, parser
|- dsl_host.rs    DSL implementation on top of the TUI state
|- dumper.rs      MFDP writer/reader, region filters, progress
|- analysis.rs    entropy, strings, histogram, export
|- compare.rs     dump diffing
|- search.rs      pattern scanner (live / dump / raw)
|- integrity.rs   SHA-256
|- i18n.rs        ru / en / fr tables + self-check key list
|- config.rs      persisted settings
|- journal.rs     session log + operation history
|- system.rs      sysinfo wrappers (processes, snapshot)
|- platform/      windows.rs - linux.rs - macos.rs (per-OS isolation)
|- cli.rs         non-interactive commands + DSL host
|- smoke.rs       22-step self test
|- ui/            theme + nine screens + chrome
```

## Safety and legality

MemForge **reads** memory for debugging, forensics and research. It does not
disable, modify or bypass protection mechanisms, and it does not write into
other processes. Use it only in authorized test environments and on systems
you own or are allowed to test. You are responsible for staying inside the law.

## License

MIT (c) UF0RS STUDIO
