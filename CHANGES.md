# Changes

Newest first. Each release adds a section with one short line per change a player can see.

## 0.42.0

- Store: 3DS, DS, and DSi game descriptions now load reliably on the first lookup, and screenshots wait cleanly until ready instead of flashing "No screenshots available"
- Store: published retro platforms now show gameplay screenshots, title screens, and box art alongside signed RetroAchievements rankings, Popular sorting, and automatic Store index refreshes
- Navigation: the bottom tab bar now gives all seven tabs equal width with Homebrew shortened to Brew on the bar, and the mobile web page tab bar keeps icons, badges, and labels aligned
- Banner: fixed the KGB Morse HOME Menu jingle to stereo sound, refreshed the title database on updates, and added a launch check for the installed banner

## 0.41.0

- Store: uncached retro platform catalogs now download automatically when you visit them, with clear offline and retry feedback, alongside live signed 3DS and DSi descriptions and dual-screen screenshots
- Emulators and Titles: live signed emulator core templates enable System > Updates > Core templates batch updates, Files > Options > Install for retro ROMs (choosing a HOME Menu icon or RetroArch folder for your console), and safe HOME Menu wrapper offloading from System > HOME Menu
- Home and Activity: smoother activity drawer and finished-row transitions, muted idle Home tab arrows when nothing is active, and cleaner finished cards without the redundant "Can be undone" note
- Releases: scannable `kgb.cia` and `kgb.3dsx` QR code PNGs are attached to GitHub Releases

## 0.40.0

- Store: choose between 3DS, DS & DSi, GBA, GB, GBC, NES, SNES, Mega Drive, Master System, Game Gear, PC Engine, PlayStation, Arcade, and more systems, with lazy per-platform catalogs and zero preloaded game icons
- Store: browse discovery shelves, ratings, popularity ranks, RetroAchievements badges, curated collections, on-demand game descriptions, dual-screen 3DS and DS screenshots, and cross-platform Play later counts
- Titles: Options > Launch as lets you pick a concrete HOME Menu core icon, ROM folder core, or installed standalone emulator for each emulated game, and Titles > Options > Launch follows your saved choice
- Titles: building a new HOME Menu icon above the 300-title limit now warns first and lets you keep the game in its ROM folder or build anyway, while in-place core swaps proceed freely
- System: Storage and power shows live HOME Menu (out of 300) and DSiWare (out of 40) gauges, and HOME Menu limits lists forwarders and ROM icons safe to offload without touching your ROMs or saves
- Settings: Games lets you choose hardware-aware Old 3DS and New 3DS default launch modes and per-system emulators, gating heavy New 3DS cores on Old 3DS and preserving per-game overrides

## 0.39.15

- Homebrew and Store: Homebrew and the game Store now have separate tabs on the console and in the web page, and the tab bar adjusts its slots so all seven labels fit cleanly
- Updates: System > Updates lists outdated Homebrew apps with their old and new versions, and pressing A on Homebrew opens straight into Homebrew updates
- Store: dual-screen 3DS and DS screenshots split cleanly onto both screens without clipping seams, and 80x96 DSiWare thumbnails fill the screens cleanly
- Titles: emulated HOME Menu icons (including wrapped RetroArch cores and bundled Red Viper titles) are recognized by their true system, shown with compact unclipped emulator names, and paired with their SD ROM files so games appear once
- Titles and Files: deleting or moving any ROM file linked to a HOME Menu icon now warns before breaking it, and active uninstalls hold HOME, lid sleep, exiting, and web reboot or power-off until they finish

## 0.39.14

- Home: file checksums no longer appear in the Activity list, Activity history, or speed graph; checksums still compute as before and large ones still appear in the log
- Store: Games search now updates as you type, keeps matching rows in sight while each letter loads, and holds the search index in memory while the keyboard is open
- Store: Games rows show a quiet platform tag (such as New 3DS, DSiWare, Demo, GBA, SNES, NES, GB, GBC, Game Gear, or PC Engine), the bottom card shows the full system name under Platform, and View > Type lists every system
- Music: pressing START waits until edited playlists finish saving before closing, and idle frames or slight Circle Pad drift no longer cancel that wait

## 0.39.13

- Store: shows the version an installed app really has, also after you updated it by other means
- Store: where nothing on the console tells an app's version, the Store, Titles and the web page show the one KGB installed, marked "KGB's record", until something else changes the app
- Store: an older second copy of an app no longer makes the Store offer the same update again and again
- Store: asks before an update replaces a title that belongs to another app by now
- Store: for an app that is on the console twice, shows the version of the copy that needs the update and names that copy
- Store: after you undo an install of the version you already had, no longer offers that version as an update
- Server: switching it off, or closing KGB, no longer holds the screens up while connections end
- Server: when the system refuses the fast socket setup, uploads are no longer held to half a megabyte a second
- Installs, pages, music and transfers no longer stall in rare cases until KGB is started again
- Camera: one that hangs costs one second once, not at every HOME, sleep and exit
- Keyboard: nothing is written, installed or uninstalled while the system keyboard is open; the web page says to close it, and uploads, folders too, go on by themselves afterwards
- Keyboard: does not open during an uninstall, nor in the middle of a folder copied from a computer
- Keyboard: updates and clearing that KGB starts by itself wait until the system keyboard has closed
- Files: a 7z archive that chains three or more methods can no longer crash KGB when opened from the web page
- Files: a 7z archive that chains more than four methods is refused as unsupported; 7-Zip itself chains two or three
- Files: a question about a file shortens a long name in the middle, so you see whether it is the .cia or the .sav
- Files and Titles: a question about renaming a file with a long name shows the old and the new name on rows of their own, with what differs in sight
- Files, Home and Titles: Options, Convert to CIA and the picture sheet show how a long file name ends
- Text: the last letter of a full row is no longer cut in the reader, the log, questions and headers
- Editor: rows with many tabs stay on the page
- Music: the console can sleep again when the sound hangs while it closes at the end of a list
- Music: B, pause and the other buttons answer at once while KGB looks past songs that do not play
- Music: a damaged MP3 ends with a message in the log instead of holding the player; one with a long hole in its data ends at the hole
- Music: songs joined in one MP3 play through, also with a large cover between them
- Music: a jump into a damaged part of a FLAC or Ogg song is refused, and the song plays on where it was
- Music: a FLAC song coded in a way KGB cannot play says "song format not supported" and is no longer called damaged
- Music: Ogg songs with a large cover start sooner
- Music: large playlists no longer slow the picker, Options and the playlist's page
- Music: a large library opens without a stop; its known songs show a moment later than before
- Music: right after the start, Delete, Rename and Add to playlist can no longer act on another playlist than the one shown
- Music: a rename that makes the playlists file too large no longer drops songs
- Music: playlists are read and saved at once also during a long upload
- Music: when playlists cannot be saved, a message says so once with the reason, such as a full SD card; "Not saved" stays on their screen until they are, and the questions at closing or launch say so too
- Music: a song moved in a playlist right after the start moves alone
- Music: playlists made by a newer KGB are left as they are; the Playlists screen says so, and edits are refused with the reason
- Music: letters that do not show are left out of titles, artists, albums and playlist names

## 0.39.12

- Keyboard: searches, names, folders and links are typed on KGB's own keys instead of the system keyboard; a list narrows with every letter, and B puts the former search back
- Keyboard: a name the SD card cannot take stays on the keys, with a note that says what is wrong with it
- Keyboard: the globe key opens the system keyboard for letters KGB's keys do not have; while work writes to the card it waits and says so
- Keyboard: renaming a file starts with the caret before its extension
- Keyboard: an update, a planned exit or power-off waits while a name or link is being typed
- Keyboard: a screenshot shows a link being typed as stars
- Store: an install says what it does: Downloading, Unpacking, Installing, or that it needs your answer
- Store: an install shows in the Store, in Titles and on Home the moment you start it, and starts only once
- Store: the install question no longer names files that an install brings and removes again; what is really deleted or replaced for good is red on both screens
- Store: add-ons of an app are ticks: choose as many as you like, with the app or alone
- Store: when an app is on the card already but KGB did not put it there, the first question says so and tells what happens to the old files
- Store: a file that an install moves and then deletes, or writes over and then moves, is named before anything runs
- Store: the store's own questions come before the download, not in the middle of the install
- Store: "Check now" works while KGB downloads or another list is checked
- Store and Titles: TWiLight Menu++ that is only partly installed says "App missing" or "Files missing"; Install repairs it, and Launch waits for it
- Long questions grow over the whole touch screen before they scroll
- Home: a running job no longer says 100 % before it is done, and no longer counts back
- Home: a job that ended well shows OK in a green pill; its size is in the opened row
- Titles: TWiLight Menu++ and other DS-type apps can be launched from Titles and from the web page
- Titles: an installed app is no longer told as missing when the console's title list could not be read
- Titles: what is on the SD card is shown, with "System memory not read", when the console does not list the titles in system memory
- Titles: a launch that waits for the lid is dropped, with the reason, when its title was removed meanwhile
- Updates: KGB, the homebrew list and the game library each have their own row, with their own check and result
- Updates: a check by hand looks for a new KGB first and says when one was found and is downloading
- Updates: a failed check says which one failed and why
- Updates: a failed KGB download shows why, and a release that is gone or was changed can be checked again without a restart
- Updates: a homebrew list that was checked at an earlier start says when, and not "Up to date"
- Network: KGB tries the fast network mode at every start, so one bad connection no longer leaves uploads slow for good
- Network: when nothing gets through in the fast mode from two devices, KGB switches to the safe mode, for that run only
- Music: the songs in each folder are counted on the SD card again after a start, so what a computer changed shows
- Music: counting waits while a file downloads and leaves the SD card to the song that plays
- Files: the items in each folder on screen are counted on the SD card, so the number is never an old one
- Links: a password or token is hidden in more kinds of mistyped links; a correct link with an @ in it may show *** in its place
- When KGB stops on an error it notices itself, the log says at the next start where and why, also for work in the background
- The last of these errors stay in one small file in KGB's folder, without file or game names from paths
- When KGB stops on an error, its web page and network folder take no new requests while the error screen shows
- Debug: a new row, Test crash, crashes a background worker or KGB itself after a question; it refuses while a job runs or something is being saved

## 0.39.11

- Remote control shows the screens at once each time it is opened, also while the console's screens are off
- A site's certificate is checked in full once per start; later connections to it open faster
- Updates: an update is always downloaded from the release that the check found, even when a newer one was published in between
- Links: a password in a mistyped link is no longer shown on the screens and the web page, nor written to the log

## 0.39.10

- Home: the PIN and the NAND PIN stand side by side, each with its time left as a line under it; one that is off says Off in its place
- Home: the time left counts down steadily, and jumps only when the speed really changes
- Home: a job's size reads as 787 MB/1.3 GB, and its speed is on the top screen only
- Home: the arrows move through the whole tab again while a job runs
- Home: Scan and Checksum have a colour of their own, "Games table" is now "Games updates", and "LCD off in" is now "LCD off"
- HOME Menu: the banner now plays KGB in Morse code
- Screenshots are saved much faster again
- Install: none begins while KGB waits behind the HOME Menu; it says to open KGB on the console first and leaves the installed version alone
- Install: HOME or POWER pressed as an install begins always waits for it
- Updates: Cancel stops a check or a download at once, also while the site does not answer
- Updates: a check or a download from a site that hangs ends by itself
- Updates: the homebrew and game tables are written to the SD card faster
- Music: a song started just before HOME or closing the lid starts when you come back
- A console service that hangs no longer holds up the lid, the screens or closing the app
- Web page: one device that is not signed in can no longer keep the others out
- Web page: a sign-in that hangs ends after ten seconds
- System: Check network time on the Clocks page refuses a date before the app's own or after 2099
- API: `GET` no longer rereads titles or ends an upload; `POST` on the same address does

## 0.39.9

- Install: a package gets all its room before the old version is deleted, so a full SD card no longer costs the title
- Install: a cancel or a lost connection before the old version is deleted leaves it installed
- Install: when a stopped install leaves a title without its old version, its row and the log say so
- Install: a failed or cancelled install leaves the title's tickets, and a new add-on ticket leaves the other add-on tickets
- Undo: an upload, copy, extraction, conversion, export or backup that is cancelled or breaks no longer empties the undo history
- Undo: jobs that run at once no longer take each other's room on the SD card
- Files: your own .part files are never changed by an upload, a save or a cancelled upload
- Files: a name the SD card cannot read is no longer taken for a free one

## 0.39.8

- Home: the Server and Activity tabs are now one tab, with the server on the top screen and its jobs on the touch screen
- Home: B stops the server after a question, Y opens Remote install, X shows the QR code, SELECT turns the LCDs off and A opens a job's Options
- Home: a tap opens a job, a second tap its Options, and a drag scrolls the list
- Home: shows free space on NAND, the speed of the last minute and how long until the LCDs turn off
- Home: warns when Wi-Fi is not connected and when a wrong PIN was typed, with the address it came from
- Home: finished installs and updates show the title and its versions, with room for the name
- Settings: Server log level is gone; the log is in System
- Launch and When done say jobs instead of Activities

## 0.39.7

- NAND: the NAND PIN changes by itself every 30 seconds, with its timer on the Server tab, and opens NAND for one device only
- NAND: a NAND folder opened on a PC asks for the NAND PIN once after each start of KGB
- NAND: changing files on the console asks for the keys it shows instead of a PIN, and stays unlocked for 30 minutes
- NAND: turning NAND access off ends sign-ins, downloads and waiting changes at once
- NAND: after a sleep the web page may ask for a new NAND PIN
- Settings: New NAND PIN is gone; Sign out all browsers also signs out PCs with an open NAND folder
- Log: a line names the address of every app that signs in to NAND; the NAND PIN is no longer written there
- Settings the SD card refused are saved again later

## 0.39.6

- Store: A opens Options, with Details as its first row; X opens an app's screenshots, which are a row of Options too
- Store: homebrew is sorted by popularity (stars) until you choose another order
- Store: the card shows an app's stars apart from its tags, always starts with what is installed, and says when you are up to date
- Store: a newer version and its day stand out in the list
- Store: Options scrolls by touch
- System: after a crash the Log names the file that says why
- Web page: the Store sorts homebrew by stars first too

## 0.39.5

- Search in every tab, New folder, New file and New playlist open the keyboard again instead of closing KGB
- Rename and links open the keyboard with the whole text; its last letter was missing

## 0.39.4

- Store, Music: the section, view, sorting and filters you choose stay after a restart and after an update; each store you added keeps its own
- Store: an app opened from Titles leaves your filters as they are when they already show it
- Web page: sorting and filters in Files, Titles, Log and Store stay in the browser

## 0.39.3

- Titles, Store: an app is told by the name it shows on the console too, so it is no longer taken for another with the same title ID
- Store: an install asks before it replaces a title that has another name
- Store: Details shows an app's consoles, AI content, wiki address and what the store says before an install

## 0.39.2

- Store: apps show their icons, and the list shows the newest version and its day
- Store: Details tells what changed in the newest version, and shows an app's screenshots
- Store: Essentials lists what every console with homebrew needs: what is installed, outdated or missing
- Store: New shows the apps that joined in the last 30 days, also on a console that never checked before
- Store: the launcher that starts from `/boot.3dsx` is told by name, with its version and updates
- Titles, Store: updates are told by the number inside an app's package, so no app asks for the same update forever
- Titles, Store: apps that share a title ID are told apart, so an update is offered for the app you have
- Titles: Options leads from a homebrew app to its page in the Store, where it can be updated
- Titles: a homebrew app that the Store does not have says so
- Web page: the Store has the Essentials filter too

## 0.39.1

- Store: the homebrew list that 0.38 kept is replaced at the next check without an error in the log
- Files: a replace that finds the card full says to free some space

## 0.39.0

- Store: a new tab lists homebrew, and installs, updates and removes it after a sheet says what changes and where it comes from
- Store: Update all, a games catalogue with filters and search, and a list of games to play later
- Store: add other people's stores by link, typed or scanned as a QR code: up to eight, each with its own list and updates
- Store: an install asks before it replaces your own files or a newer version, deletes a folder, or changes start-up files or a game
- Store: Remove keeps files that you changed or that another app uses, and names them; undoing it brings the app back
- Web page: browse the same homebrew and games lists, and mark games to play later
- Tables: the homebrew and games lists come from their own signed repositories, and an older list is refused
- Titles: game cards show the publisher and other facts from the games list
- Titles: Delete can also remove the other files of an app, and names them first
- Titles, Files: Delete says whether Undo brings the items back, and which HOME Menu icons stop working
- Files: an item that undo fails to take stays instead of being deleted forever
- Files: after lost power, a file that was being replaced is back, and unfinished copies and extractions are cleared
- Files: copying a homebrew program over an older one keeps the old one in Undo, or asks first
- Files: more packages can be marked than the queue takes; the rest stays marked
- Files: a folder that is receiving an upload cannot be deleted, moved or replaced
- Files: open pages close when their item is gone, and never act on its neighbour
- Editor: KGB no longer closes over unsaved text; Discard is now START, so typing cannot trigger it
- Activity: a failed job says what to do
- Music: deleting a song keeps its place in Favorites and playlists, and Undo brings it back there
- Settings: a power cut during a save no longer loses playlists, settings, links or the Done list
- Server: with the lid closed it survives a short loss of Wi-Fi, and answers again after a sleep
- Server: page and NAND guesses are counted apart, so knowing one PIN no longer helps with the other
- Remote: screenshots hide PINs and passwords, and pages can no longer press through questions that lose data or dismiss KGB's own update
- Remote: `settings.ini` can no longer be downloaded or copied
- Updates: an unsigned or older KGB installs only from the SD card, by a press on the console itself, and the question says that the package is KGB
- Installs: HOME and POWER wait until an install or copy has ended, and the screen says so
- Installs: the same package asked for twice is queued once, and a crashed install no longer stops the next
- Every message and menu option starts with a capital
- Search finds accented and full-width letters by their plain forms
- Fixed: installing dozens of marked packages at once could drop some of them with "Not started"
- Fixed: updating KGB with another install waiting left the console stuck, with HOME and POWER off
- Fixed: KGB could crash while closing, on a damaged small file, or on a very short background job
- Fixed: damaged pictures and huge Vim counts could use up memory or freeze KGB
- After updating: if you ever copied `settings.ini` or shared a screenshot of the Server tab, choose New app password and New NAND PIN

## 0.38.0

- Server: web UI and WebDAV file access over Wi-Fi with rotating PIN and app password
- Titles: 3DS, DSiWare, DS, GBA, and homebrew with saves and installs
- Files: SD and guarded NAND browser with archive extraction, text editor, and undo
- Music: built-in MP3, WAV, FLAC, and OGG player with library views, playlists, and cover art
- Remote: HTTP API, live screen mirroring, and remote control with console-only secrets
- Updates: signed KGB self-updates, homebrew checks, and verified HTTPS
