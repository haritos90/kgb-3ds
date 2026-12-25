# Changes

Newest first. Each release adds a section with one short line per change a player can see.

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
