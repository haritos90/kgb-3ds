<p align="center"><img src="docs/banner.png" width="512" alt="KGB: Konsole Governance Bundle"></p>

# kgb-3ds — Konsole Governance Bundle for the 3DS family

**KGB** (*Konsole Governance Bundle*) takes care of your Nintendo 3DS: it surveys every game, save, update, DLC and file on the console and helps to govern them all from one app, directly on-device and remotely over Wi-Fi.

**The Bundle runs on a need-to-know basis.** Anyone who only wants to play never has to know too much — no GBA modes, forwarders, DSiWare slot limits, folder layouts or emulator wiring to keep straight. Files go in, games launch, and KGB quietly handles the bureaucracy. Those with higher clearance still have the full dossier at hand: installed titles with updates and DLC, saves, SD and NAND files, WebDAV, live logs and remote control.

- **Console intelligence:** installed titles with updates and DLC, DS and GBA games, uninstall by parts, storage and hardware facts
- **Remote control over Wi-Fi:** a web page for desktop and phone browsers, WebDAV for file managers, a one-scan QR code and `kgb.local`
- Install `.cia`, `.tik`, `.3dsx`, `.nds`, `.srl`, `.dsi`, `.gba` or `.sav` files from the web page or on the console — the bundle puts each where it belongs
- **On-console file control:** browse the SD card with picture previews and ZIP, 7z and RAR extraction, concurrent transfers, queued installs and resumable uploads
- **Supply line:** a Store tab that installs, updates and removes homebrew, and a games catalogue to keep a list of what to play next
- **Listen in:** built-in SD music player (MP3, FLAC, Ogg, WAV) with album art, playlists and lid-closed playback
- **Plant an agent:** point an AI agent or script at [one HTTP API](API.md) to organize and send batches of ROMs, files, music, saves and archives — while KGB lists every change on its Home tab

Works on every Nintendo 3DS model (the New 3DS family is fastest). Requires custom firmware (Luma3DS).

## Install

- **CIA:** install `kgb.cia` with FBI or another title manager so KGB appears on the HOME Menu.
- **3DSX:** copy `kgb.3dsx` to `/3ds/` and start it from the Homebrew Launcher.
- **Updates:** installed as a CIA, the bundle can fetch its newest release at startup and install it when you approve (`System → Updates → KGB updates`). An older release goes back on from the SD card, on the console; over Wi-Fi it is refused.

## Connect

Start KGB. The top screen displays the address (`http://kgb.local` where mDNS/Bonjour works on Windows 10+, Linux, macOS and iOS, with the IP below) and the PIN, which changes every 30 seconds. Press `X` for a QR code that opens the web page and grants one browser clearance without typing the PIN (`Settings → QR code access` sets how long the code stays valid).

| With | How |
|---|---|
| Any browser (PC, Mac, phone) | Open the address and enter the PIN shown now. The browser stays signed in when the PIN changes. |
| File-transfer & WebDAV clients | Connect over **WebDAV (HTTP)** to the address with any user name and the app password as password (such as WinSCP, Cyberduck, RaiDrive or rclone — recommended on Windows, since Explorer blocks plain HTTP WebDAV sign-in by default). |
| Built-in desktop file managers | **Linux (Files, Dolphin):** connect to `dav://kgb.local` (or `dav://<IP>`). **macOS (Finder):** Go → Connect to Server with the address. Any user name, app password as password. |
| Phones (Android, iOS) | Open the address in a browser, or use any file manager with WebDAV support and the app password. |

The app password is for programs, which send the same password again and again; the PIN would stop working for them within a minute. Turn on `Settings → App password` on the console: `New app password` below it shows its 16 letters, which stay the same until you make a new one. Leave the user name blank or type anything. Turning the PIN off in Settings opens the console to everyone on the network, so do that only on a network you trust.

Scripts and other programs can use the same server through its HTTP API, described in [API.md](API.md).

## Install files and games

Drop files onto **Install files** on the web page, or pick an existing file in **Files** (web page or console) and press **Install** (or **Install and delete**). The bundle places each format where it belongs:

- `.cia` and `.tik` install directly without using SD space; existing titles are replaced.
- `.3dsx` goes to `/3ds/`.
- `.nds` and `.srl` (DS games) go to TWiLight Menu++'s game folder (`/roms/nds/` by default); DSiWare (`.dsi` or DSi-only headers) goes to `/roms/dsi/`.
- `.gba` goes to the folder `open_agb_firm` last opened (`/gba/` by default).
- `.sav` goes to the `saves` folder beside its DS game.
- Existing files of the same name are kept and the upload is refused; other types are refused.

WebDAV only stores files and does not trigger an install. DS and GBA games stay plain files, yet **Titles** lists them right beside installed titles so deleting a game (and optionally its save) works from one place.

### On the console

Six tabs on the touch screen; the top screen shows the list or the details of what is selected.

| Tab | What it does |
|---|---|
| Home | On the top screen the server: address, PINs, connected devices, speed and free space. On the touch screen start or stop it, install from links, show the QR code, and follow running and finished work with size, speed and time left; the list survives a restart; cancel one or all |
| Titles | Installed titles with updates and DLC, plus DS and GBA games; properties, launch, uninstall |
| Store | Homebrew to install, update and remove, with icons, change notes and screenshots, and with what is installed, new, outdated or essential; up to eight stores of other people, added by link or QR code; a games catalogue with a list to play later |
| Files | The SD card: copy, move, rename, delete, install, extract, view pictures |
| Music | SD music player (MP3, FLAC, Ogg, WAV): folders, artists, albums, playlists, album art, lid-closed playback |
| System | Console and storage details, settings, log, reboot, power off |

`L` and `R` switch tabs; every action works by both touch and hardware button. On the Home tab `SELECT` turns the screens off while the bundle keeps serving, and closing the lid keeps serving too unless lid sleep is switched on.

## Good to know

- **Wi-Fi ceiling:** transfers top out around 1.8 to 2.1 MB/s close to the router.
- **Background work:** long operations are listed on the **Home** tab; the `HOME` button is disabled and `POWER` waits while an install writes.
- **Lid and battery:** a title launched from the web page while the lid is closed starts as soon as you open it; low battery prompts before installing, and at 10% or less installs are refused.
- **Store installs:** before anything is installed, a sheet says what an app changes on the card, which of its folders hold files KGB did not put there, and which sites it downloads from. Add-ons are ticks, and the store's own questions come before the download. KGB asks again before an install deletes a folder, changes start-up files it had not named, replaces files of yours or of another app that it had not told of, or loses a file that Undo cannot keep.
- **Stores you add:** `Store → View → Section → Add a store` takes the `https` link of a UniStore file (`.unistore`), typed or scanned. Its apps come from the store's author, and KGB does not vouch for them; it refuses their changes to start-up and system files. An app that Homebrew has too is marked, and updates come from the store an app was installed from. Removing a store keeps its installed apps, which you can delete in Titles.
- **DS games:** launching a DS game hands off through TWiLight Menu++ (must be installed).
- **Internal memory (NAND):** hidden unless enabled in Debug options, stays read-only over Wi-Fi behind its own PIN, and holds back console-identifying files and system saves over the network. Settings live in `/3ds/kgb/settings.ini` and are never exposed over Wi-Fi.
- **Links with a password or a key:** while you type a link on the console, KGB's own screenshots show stars in its place, and Remote control does not show the touch screen. A screenshot taken with the Luma3DS menu copies the screen as it is and shows the typed link in clear.
- **No games included:** KGB contains no games and downloads none. Numbers follow your language or a chosen format in Settings (the web page matches it).

<details>
<summary>HTTPS/TLS 1.2 links, homebrew and games tables, protected NAND files, and <code>.3dsx</code> launch codes</summary>

#### HTTPS links and TLS 1.2

An `https` link that you give KGB to install is fetched over TLS 1.3 first. When a site answers that it does not speak TLS 1.3, the bundle retries the same address once over TLS 1.2 (ECDHE P-256 with AES-GCM); timeouts, drops or cancels never trigger a second try, and one deadline and one Cancel cover both. As with TLS 1.3, certificates are not verified (matching FBI's remote install), so only paste links you trust. Updates, the two tables and everything the Store downloads never use TLS 1.2, and the Store refuses a site whose certificate does not check. Verbose logs record the protocol and suite used.

#### Homebrew and games tables

The Store reads two tables from GitHub, each published as three files: `homebrew.tsv`, `homebrew.sha256` and `homebrew.sha256.sig`, and the same three named `games`. For a console without internet access, copy the three files into `/3ds/kgb/import` on the SD card; the next check takes them from there. A table that is damaged, unsigned or older than the one on the console is not used: `.refused` is added to the names of its files, and `System → Log` names the reason. To start a table afresh, for example when every new one is refused as older, delete `/3ds/kgb/homebrew.sha256` or `/3ds/kgb/games.sha256` in `Files` on the console: the next check then takes the published table.

The `.sha256` file has two lines, each closed by a line feed (`\n`): the SHA-256 of the table in hex, then `signed`, one tab, and the time the table was made, in whole seconds since 1970-01-01 UTC. The `.sig` file is the 64-byte Ed25519 signature of the whole `.sha256` file. For example, 83 bytes:

```
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
signed	1795700000
```

A console that has a table with a time takes no table with an earlier time, with no time, or with the same time and another SHA-256. A second line that is missing or looks different counts as no time.

`homebrew.sha256` may have a third line: `icons`, one tab, and the first 32 hex digits of the SHA-256 of `homebrew.icons`, one file with the icons of the apps. After each successful homebrew check KGB fetches it when that line names another file than the one on the console. It comes from GitHub alone, not from `/3ds/kgb/import`.

#### Protected NAND files

Over Wi-Fi, KGB holds back files that identify the console anywhere in internal memory: security info, friend code seed, SD key, hardware calibration, ticket list, temporary title list, DSi factory logs, hardware info, settings, key file and everything inside the system saves folder (Wi-Fi passwords and parental PIN). Renamed copies on the console, system saves moved out of their folder and copies on the SD card are not covered; on-console **Files** can still copy them all.

#### When a `.3dsx` will not launch

Before closing, KGB checks that a `.3dsx` is whole. If not, Launch reports `"This .3dsx homebrew is broken:"` with a code (also written to `System → Log`, alongside `has X of Y` sizes for truncated files `3DSX-4` to `3DSX-8`):

| Code | What it means | What to do |
|---|---|---|
| 3DSX-1 | Empty file, or shorter than its header. | Copy again and compare size with the original. |
| 3DSX-2 | Not a `.3dsx` header (another file type or a Mac `._` leftover). | Check you copied the `.3dsx` itself, not a ZIP, web page or `._` file. |
| 3DSX-3 | Impossible internal sizes; damaged or not built for 3DS. | Download again; if it repeats, report the code to the program's author. |
| 3DSX-4 | Ends right after the header, inside relocation counts. | Copy again. |
| 3DSX-5 | Ends inside code. | Copy again. |
| 3DSX-6 | Ends inside read-only data. | Copy again. |
| 3DSX-7 | Ends inside data. | Copy again. |
| 3DSX-8 | Ends inside relocation tables. | Copy again. |

If `X` is close to `Y`, a copy stopped short; if a fresh copy fails with the same code and sizes, report both to the program's author.

</details>

## Credits

| Project | Credited for |
|---|---|
| [ftpd](https://github.com/mtheall/ftpd) | Joining Wi-Fi, keeping StreetPass and SpotPass off it, turning the screens off |
| [GodMode9](https://github.com/d0k3/GodMode9) | Converting a cartridge image to a CIA; the version in a GodMode9 FIRM |
| [FBI](https://github.com/Steveice10/FBI) | Pending titles, game card titles, save data, icons and DS banners, region bits, launching |
| [3DSident](https://github.com/joel16/3DSident) | The facts on the Debug page |
| [Universal-Updater](https://github.com/Universal-Team/Universal-Updater) | Connection timeouts; its Universal-DB is the source of the homebrew table, collected by [universal-homebrew-info](https://github.com/haritos90/universal-homebrew-info) |
| 3hs | The ticket database layout, installing over a title, content paths, writing large files |

## License

GPL-3.0-or-later. The release zip carries `THIRD-PARTY.md`: the licences and notices of what the bundle contains, among them the Inter and Noto Sans Symbols 2 fonts (SIL Open Font License 1.1), libctru, newlib, Rust's standard library and every crate, such as [embedded-tls](https://github.com/drogue-iot/embedded-tls) for HTTPS and [ed25519-compact](https://github.com/jedisct1/rust-ed25519-compact) for signatures. The games table it downloads, with known updates and DLC, comes from an external listing of published titles and [3dsdb](https://github.com/ghost-land/3dsdb) (GPL-3.0).
