# KGB network API

KGB's server answers two kinds of requests on one port: a JSON API under `/:api/`, and plain HTTP with WebDAV on every other path, which serves the console's files. The web page the app serves uses the same routes, so everything the page does can be scripted with `curl` or any HTTP client. This file lists every route, what it needs, what it answers and what it refuses.

It was written from the code and the loopback tests under `server/tests/loopback/`. A test (`server/tests/api_doc.rs`) keeps the list complete: every route the server registers is named below with its method and path, and no route is named that the server does not register. The test checks route names and error codes only; the rest is written by hand, so where this file and the code differ, the code is right.

- [Reaching the console](#reaching-the-console)
- [How answers look](#how-answers-look)
- [Routes](#routes)
- [Files and WebDAV](#files-and-webdav)
- [Errors](#errors)
- [What is not promised](#what-is-not-promised)

Examples are answers of the stand-in for the console that the loopback tests use, run on a computer. Their addresses are changed to the sample network 192.168.1.x; the model, firmware, sizes and times are the stand-in's, not a console's, and long answers are shortened.

## Reaching the console

### Address and port

The app's top screen shows the address: `http://kgb.local` where mDNS works, and the console's IP address below it. The server speaks plain HTTP only, with no TLS, and keeps connections alive. It listens on the port the settings name, 80 by default; when that port is taken it tries 80, 8080, 8000, 8888, 5000, 8081 and 3000 in that order. `GET /:api/info` reports the port in use. An mDNS query from outside the console's network gets no direct answer, and no more than ten replies a second go to single devices and ten to the whole network.

The console answers six requests at once and lets eight more connections wait; one past those, or one that waited ten seconds, gets 503 with `Retry-After: 1` and no body. An address none of whose requests was let in yet gets at most three of the six and four of the eight, so it cannot keep the others out; the first request with a right PIN, cookie or app password lifts that, and with the PIN off any request does.

### The `/:api/` prefix

Every API path starts with `/:api/`. The colon is there because file and folder names on the SD card cannot hold a colon, so no path of a file can be taken for an API name, and no API name can hide a file. Everything that does not start with `/:api/` is a path on the console's storages, described in [Files and WebDAV](#files-and-webdav).

Query values are percent-decoded and `+` is a space. In file paths `%XX` is decoded and `+` stays a plus. A path may not hold a `..` part, a name longer than 255 UTF-16 units, a control character or any of `\ : * ? " < > |`, and no name may end in a space or a dot; such a path answers `invalid_path`. Doubled and trailing slashes and `.` parts are ignored.

An API path takes only the methods this file lists for it. Any other method, `HEAD` and `OPTIONS` included, answers 405 `method_not_allowed` with an `Allow` header naming the methods that run. A name that is not a route answers 404 `unknown_endpoint`.

### Signing in

The console draws a 6-digit page PIN anew every 30 seconds from app start while its screens are lit and shows it on the Home tab; Settings can turn the PIN off. Programs that connect repeatedly can sign in with a 16-letter app password from Settings instead.

| PIN | A request needs |
|---|---|
| Off | Nothing, except for the NAND paths below. |
| On | The app password (while App password is on) or a current page PIN as the password of HTTP Basic authentication, with any user name, or the session cookie `kgb` that `POST /:api/session`, the PIN page's form or a QR code ticket sets. |

With the PIN on, every route needs it except `POST /:api/session` and `POST /:api/session/end`. A request without it answers 401 `unauthorized`.

```
curl -u :kmtp-rvxe-hwqa-bzcn http://192.168.1.30/:api/info
curl -i -d pin=123456 http://192.168.1.30/:api/session
curl -b 'kgb=<token from Set-Cookie>' http://192.168.1.30/:api/info
```

- **PINs and expiry:** The console's Home tab shows the page PIN while PIN is on, and the NAND PIN while NAND access is on. Both change every 30 seconds, at the same moment, and the NAND PIN also as soon as somebody signs in with it. The PIN shown now and the one from the 30-second window before it both open, a NAND PIN only for the first address that opened NAND with it; a browser that signed in stays signed in after the PIN changes. A PIN from the 5 minutes (ten windows) before those, a PIN shown before Sign out all browsers, a NAND PIN shown before NAND access was turned off or the PIN was turned off or on, a NAND PIN that another address signed in with, a hand-set page PIN or a fixed NAND PIN kept from an older version, or one of the twelve NAND PINs that programs last signed in with (three of one address at most), also in an earlier run of KGB, answers 401 `pin_expired` and is not counted as a wrong try; an expired page PIN sent as the NAND PIN is counted as one. An answer that asks for the NAND PIN again also has `"detail":"nand_pin"`, and its `fix` names the NAND PIN. A newly drawn PIN never equals any PIN of either kind kept from the last twelve windows, nor any other PIN that answers `pin_expired`.
- **App password:** Programs (Finder, Cyberduck, `curl`, scripts) sign in by HTTP Basic with the 16-letter app password from Settings (any user name; dashes and letter case are ignored) while both PIN and App password are on. A browser's PIN form and `POST /:api/session` take a 6-digit PIN only, never the app password. The app password never opens NAND, never proves an address for the wait for all, and survives Sign out all browsers; New app password replaces it without signing browsers out.
- `POST /:api/session` takes a PIN as a form body, `pin=123456` or `nand_pin=135791` (spaces as the Home tab shows it are ignored), whatever its `Content-Type`. A right PIN answers 204 with `Set-Cookie: kgb=<32 hex digits>; Path=/; HttpOnly; SameSite=Strict` (or `kgb_nand=...` for NAND). An expired PIN answers 401 `pin_expired` without counting; a wrong PIN answers 401 and counts as a wrong try; a body with no PIN field answers 401 `unauthorized`. With the PIN off and NAND access off, any `pin` value answers 204 and sets no cookie.
- `POST /:api/session/end` answers 204 and ends the sessions the request's cookies name; its `Set-Cookie` headers clear `kgb` and `kgb_nand`. It needs no PIN.
- A browser signs in by posting the PIN page's form, `pin=...` (or `nand_pin=...`) as `application/x-www-form-urlencoded`, to any file path: the answer is 303 back to that path with the cookie set. The QR code on the console opens `/` with a one-use `ticket` that signs one browser in without the PIN and expires; a ticket is not part of the API.
- **Sessions:** Cookies belong to the console's access number (and NAND cookies also to the NAND access number), so they outlive the changing PINs until KGB quits, Sign out all browsers, or turning the PIN off or on; NAND cookies also end when NAND access is turned off, or after 15 minutes without use, and each opens NAND only from the IP address it was given to. When the console wakes and its clocks disagree about how long it slept, NAND cookies end and the PINs shown before answer `pin_expired`. Sign out all browsers, turning the PIN off or on, and turning NAND access off also cut off every NAND download, checksum and listing still running. The web page asks the console for news every few seconds while it is in view, which counts as use. A sign-in judged while the access number moved proves nothing and sets a cookie that opens nothing; a NAND sign-in judged before NAND access was turned off proves nothing in NAND and its NAND cookie opens nothing. The console keeps the sixteen most recently used cookies of each realm.

#### The NAND PIN

The two NAND folders, `/!ctrnand` and `/!twlnand`, form a second realm with a second PIN. They are open only while debug is on and NAND access is on in Settings; otherwise every NAND path answers 404 `not_found`, as a missing folder does, once the request has passed the normal PIN. A request reaches the NAND realm when its `path` query (API routes) or its path or `Destination` header (files) lies in a NAND folder. It then needs the NAND PIN, sent by HTTP Basic or `POST /:api/session` (`nand_pin=...`), or the cookie `kgb_nand`, which expires after 15 minutes without use and opens nothing from another IP address. The app password never opens NAND. A request that proves only the normal PIN answers 401 `nand_pin_needed` with the challenge realm `KGB NAND`. The NAND PIN also opens everything the normal PIN opens. `info.nand_access` and `info.nand_locked` tell a client where it stands. The NAND PIN is for the network only: on the console, keys pressed there unlock NAND changes for 30 minutes. While they are unlocked, a change or an editor save asks nothing, except in a high-risk file, which asks for its own keys every time. While they are locked, the keys an editor save asks for let that one save through and unlock nothing.

A program that sends a right NAND PIN by HTTP Basic, such as a mounted WebDAV folder, is signed in: that PIN goes on opening what the NAND PIN opens, from that program's IP address only. The sign-in ends when KGB quits, NAND access is turned off, all browsers are signed out, or the PIN is turned off or on; until then no time without use and no wrong PIN ends it, though a locked address holds it like any other PIN. From then on the PIN answers `pin_expired`, and the program needs the NAND PIN shown now. From any other address the PIN answers `pin_expired` from its first use on, and the console shows a new one, so two computers need a NAND PIN each. A program that sends its own PIN is never counted as guessing, whatever path it asks for. The console log has one line for each such sign-in, with the program's address and no PIN. While the PIN is off, a password sent for any other path is not read: a program must then open a NAND folder within the minute in which the console takes the NAND PIN. The console keeps eight such sign-ins, two for each address, and drops the one used longest ago, whose program then needs the NAND PIN shown now. A script that sends a new NAND PIN by HTTP Basic each time takes these places from a folder mounted on the same computer: let it sign in once with `POST /:api/session` and send the cookie. HTTP is not encrypted: whoever reads the network's traffic reads the PIN and the cookie too. Both open NAND only from the address that signed in, until the sign-in ends. A NAND PIN that was sent and opened nothing yet, because its address was held or because the PIN is off and the path was no NAND path, belongs to no address: whoever sends it first within its minute signs in.

#### Wrong PINs

Five different wrong PINs from one address are free; each further one locks that address for 2 seconds, doubling each time up to 5 minutes. The same wrong PIN repeated counts once within one 30-second PIN window. After ten wrong PINs from all addresses together, every new address also waits, 1 second doubling up to 5 minutes, while wrong PINs from two or more addresses are behind the count (one address's wrong PINs lock only that address). An address whose first wrong PIN comes beside a single other guesser behind the wait may try once more past the wait. Wrong PINs and locks survive server restarts; Sign out all browsers also ends the wait for all. While an address is locked, a request from it that carries a 6-digit PIN answers 429 `too_many_tries` with `Retry-After` in seconds, holding every client at the locked address, including a program that sends the right PIN. A held browser's 429 normal PIN page also tells the user that scanning the console's QR code signs in at once; a held NAND sign-in stays on the NAND PIN page without the QR code line.

Only a password shaped as a 6-digit PIN waits and counts: a wrong app password (or any other password not shaped as a 6-digit PIN) answers 401 and is never held or counted, and a right app password is let in even while its address is locked or the wait for all is in force. A request whose cookie is enough for its path is never locked, and its password is never read. An address whose last PIN was right, or that signed in with a QR code ticket, passes the wait for all for the realm it proved, until its next wrong PIN, which is counted and ends that proof (never its own address's lock). A cookie, the app password and a request made while the PIN was off prove nothing. Sign out all browsers and turning the PIN off or on forget every proof, NAND's too; turning NAND access off forgets NAND proofs, and no proof outlives the app's run. The PIN a program signed in to NAND with keeps its address's proof but does not bring back one that a wrong PIN ended. An address that passes the wait with the page PIN alone gets no `pin_expired` for a NAND PIN another address uses: it answers as a wrong PIN does, and counts. A sign-in judged while the access number or NAND access changed proves nothing in the affected realm. Wrong tries are forgiven one every 5 minutes, or all at once only when a person signs in through the PIN page's form with the widest guarded PIN (the NAND PIN while NAND access is on, otherwise the page PIN), or through a QR code link's ticket while NAND access is off; a right PIN sent by HTTP Basic, WebDAV or `POST /:api/session` proves its address and forgives nothing.

In the console log, refusal lines (wrong app password, expired PIN, unaccepted link ticket and other refused requests from unauthenticated addresses) share a budget of 8 lines per 30-second window across all kinds, each kind logged once per address, followed by one `AUTH more refusals: not written this half minute` line; the windows run from app start whether or not a PIN is drawn. Counted wrong PINs (with the first lock and first pause lines) and lines of requests let in are always written.

#### The challenge header

A 401 carries `WWW-Authenticate: Basic realm="KGB: app password as password, any user name"` (or `Basic realm="KGB NAND"` for NAND), so `curl` and other clients can prompt. When the request has the header `X-Requested-With` or a session cookie, which only the web page sends, the header is named `X-WWW-Authenticate` instead, so a browser shows no prompt of its own.

### Requests from other sites

A web page on another site, or a script on a page you opened, can make your browser send requests to the console. The server refuses them before it looks at the PIN.

| What the request has | Answer |
|---|---|
| A `Host` that names anything but an IP address, `localhost`, a name ending in `.local` or a name without a dot; `kgb.local`, `192.168.1.30` and `console` pass | 421 `wrong_host` |
| An `Origin` that is not the page's own authority, or is `null` | 403 `cross_site` |
| `Sec-Fetch-Site: cross-site` or `same-site`, except a `GET` or `HEAD` that opens a file path as a page, with `Sec-Fetch-Mode: navigate` or none | 403 `cross_site` |
| A request to a `/:api/remote/` route without the header `X-Requested-With` | 403 `cross_site` |

Over plain HTTP a browser sends no `Sec-Fetch-Site` to a console: that header goes only to `https://` addresses and `localhost`, and its row is a second lock for where one comes. What stops another site is the `Origin`, which a browser puts on every request of another site other than `GET` and `HEAD`, and the session cookie, which is `SameSite=Strict` and stays away from a request another site makes. With the PIN off there is no cookie, so another site's `GET` runs: it changes no file, upload, title, job or setting, and the site cannot read the answer.

The server sends no CORS headers. `curl` and other scripts send none of these headers and pass. An HTTP/1.1 request must carry a `Host`; the check reads the name in it.

## How answers look

### Success

Answers are JSON with the header `Content-Type: application/json; charset=utf-8` and `Cache-Control: no-store`, except where a route says otherwise. Names are in snake_case and numbers are integers: sizes are bytes, `mtime`, `made`, `added`, `ended_at` and the `when` of undo entries are seconds since 1970 (the `when` of a backup is text), and a name ending in `_ms` is milliseconds. A value the console does not know is `null`, or the field is absent.

| Status | Means |
|---|---|
| 200 | An answer with a body. |
| 201 | Something was created or installed. |
| 202 | A job was accepted or a part of an upload arrived; see [Jobs](#jobs). |
| 204 | Done, nothing to say. |
| 206 | Part of a file, for a `Range`. |
| 207 | A WebDAV multi-status body. |
| 304 | Not modified, for a conditional `GET`. |

### Errors

An API route that fails answers the status of its error and this object. The same fields stand in `recent` rows and `tree` lines for the thing that failed, and inside the `values` of some `log` lines.

```
{"code":"not_found","error":"Not found","fix":"Check the path","detail":"No such file or directory (os error 2)"}
```

| Field | Holds |
|---|---|
| `code` | A stable word that tells failures apart. Clients should branch on it. The full list, with the status of each, is under [Errors](#errors). |
| `error` | What went wrong, in words. |
| `fix` | What to do about it, in words. |
| `detail` | What the system said, only when it said something. It is the system's own text, so it can differ between consoles. |

`error` and `fix` follow the console's language setting, English by default, so match on `code`, not on the text. Some answers carry the fields beside others: a `path` in `tree` lines and in the `failed` list of a restore, a `link` in an install's list of links.

An error on a file path, one outside `/:api/`, is plain text, `error, fix` with the detail in parentheses, for example `Not found, check the path`. It is JSON when the request has `Accept: application/json`. A browser that navigates to a file path and must sign in gets the PIN page as HTML. Errors also carry `Allow` (405), `WWW-Authenticate` (401) and `Retry-After` (429) as described above, and `Retry-After` with 503 `keyboard_open`.

### Jobs

Work the console lists on its Home tab is a job: an upload, an install, a copy, a hash, a backup. Two ways to follow one:

- `GET /:api/transfers` lists the jobs running or waiting now, each with an `id`, how much is `done` of `total`, its `rate` in bytes per second and its `eta` in seconds, the time left that the Home tab on the console shows too.
- `GET /:api/recent` lists the jobs that finished, oldest first, with their outcome: `state` is `done`, `warning`, `failed` or `cancelled`, and a failed or cancelled one carries the error object's fields.
- `POST /:api/cancel` with the job's `id` stops it, unless only the console may cancel it (`console_only` in `transfers`). A cancelled job ends with the error `cancelled`; one the console dropped before it began ends `cancelled` with the reason as its error, such as `nand_off`.

Which routes answer when:

- A route that does its work in the request, such as hashing, a backup, a restore, uninstalling or a file upload, answers when the job ends. Another client sees the job in `transfers` meanwhile.
- `POST /:api/install` answers 202 at once when it has queued the install; its jobs then show as `queued` and `install`, and their end in `recent`.
- `POST /:api/launch`, `POST /:api/reboot` and `POST /:api/poweroff` answer 202 `{"ok":true}` when the console accepted the action, and the app closes afterwards. A launch asked while the console's lid is closed answers `{"ok":true,"waits":"lid"}`: the title starts when the lid opens. A reboot or a power-off does not wait for the lid. While text typed on the console is unsaved, all three answer 409 `unsaved_text`: the person at the console saves or drops it.
- A ranged upload answers 202 `{"received":N}` with `X-KGB-Upload` for every part but the last. To resume after a break, ask `POST /:api/part` or `POST /:api/install/{name}` how many bytes the console holds: it ends your own upload that broke off without the console noticing, and tells where to go on. The same addresses with `GET` only tell.

## Routes

Each table lists, for one group of routes, the method and path, the query and body, what it does, what it answers, and what it refuses besides what every route can answer: 401, 403 `cross_site`, 421 and 429 as described above. Placeholders in braces stand for a value. A query switch, such as `load=1`, is on only when its value is `1`. A route names its own error codes; the ones that come from the system, such as `failed` for a card that cannot be read, are not repeated.

### Facts and jobs

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/info` | `load=1` adds `load` and `peers` | Reports the console, its storage, its settings and the state of its jobs. | 200, an object | Nothing of its own. |
| `GET /:api/types` | none | Lists the file types an install takes and the pages open. | 200, an object of comma-separated extensions | Nothing of its own. |
| `GET /:api/transfers` | none | Lists the jobs that are running or waiting. | 200, an array | Nothing of its own. |
| `GET /:api/recent` | none | Lists the jobs and installs that finished, oldest first. | 200, an array | Nothing of its own. |
| `GET /:api/downloads` | none | Lists unfinished link downloads kept on the card, newest first. | 200, an array | Nothing of its own; requires signed-in access like `transfers`. |
| `GET /:api/log` | `since={n}`, the `seq` of the last answer, default 0 | Lists the log lines written after `since`. | 200, an object with the new cursor and the lines | 400 `invalid_sequence` for a `since` that is not a number. |
| `POST /:api/cancel` | `id={n}` for one job, `every=1` for all, `all=1` for the running install and the queued ones; with none, only the running install | Cancels jobs. | 200, `{"cancelled":n,"skipped":m}`: `cancelled` jobs were asked to stop; `skipped` ones only the console may cancel, and they keep running | 400 `invalid_transfer_id` for an `id` that is not a number. An `id` that names no job answers `{"cancelled":0,"skipped":0}`. |
| `POST /:api/screens` | `on=1` lights the console's screens, `on=0` darkens them | Does what SELECT does on the console. | 204 | 400 `invalid_request` for a missing or other `on`. |
| `POST /:api/when_done` | `value=nothing`, `exit`, `restart` or `power_off` | Plans what the console does when its jobs end. | 204 | 400 `invalid_request` for another `value`; 409 `no_activity` for a plan other than `nothing` while no job runs. |

`info` answers, shortened:

```
{"name":"KGB","version":"0.34.12","model":"Host","new3ds":true,"firmware":"macos","ip":"192.168.1.30","host":null,"port":80,"uptime":0,"connections":1,"devices":2,"rx":14,"tx":0,"sd":{"free":157241597952,"total":944000466944},"nand":null,"battery":null,"charging":false,"battery_lasts_bytes":null,"battery_rate_state":"unread","battery_rate":null,"battery_rate_minutes":null,"battery_watts_tenths":null,"wifi":3,"installs":{"ok":0,"failed":0,"queued":0},"settings":{"pin":false,"autostart":true,"web":true,"lid":"serve","mdns":true,"date":"MM/DD/YYYY","time":"HH:MM","web_theme":"browser"},"marks":{"decimal":".","group":","},"debug":false,"load":null,"clock":"23:27","date":"12/17/2026","nand_access":false,"nand_locked":false,"titles":1,"gamecard":null,"log":{"time":"23:27:09","type":"success","text":"PUT /notes.txt 11B"},"when_done":"nothing","ended":3,"store":2,"undo":true}
```

| Field | Holds |
|---|---|
| `name`, `version` | The app's name and release. |
| `model`, `new3ds`, `firmware` | The console model, whether it is a New 3DS, and its firmware. |
| `ip`, `host`, `port` | The console's address, the name it announces by mDNS or `null`, and the port in use. |
| `uptime`, `connections`, `devices` | Seconds the server has run, connections accepted, and devices heard from lately. |
| `rx`, `tx` | Bytes received and sent since the server started. |
| `sd`, `nand` | `{"free","total"}` in bytes; `nand` is `null` when the console does not report it. |
| `battery`, `charging`, `wifi` | The charge in percent or `null`, whether it charges, and the Wi-Fi bars, 0 to 3. |
| `battery_lasts_bytes` | Installs smaller than this many bytes last on the battery; `null` while charging or unknown. |
| `battery_rate_state` | `unread`, `charging`, `measuring`, `under` or `figure`. |
| `battery_rate`, `battery_rate_minutes`, `battery_watts_tenths` | The drain in percent of a full charge an hour, the minutes it was timed over, and the power in tenths of a watt. The first is set for `figure` and `under`, the other two for `figure` only; `null` otherwise. |
| `installs` | Installs `ok`, `failed` and `queued`. |
| `settings` | The settings the web page may read: `pin`, `autostart`, `web`, `lid` (`serve` or `sleep`), `mdns`, `date`, `time` and `web_theme`. Never a PIN. |
| `marks` | The decimal and group marks the console writes numbers with. |
| `debug` | Whether debug is on. |
| `load` | With `load=1` and a console that can tell: `cores` (`core` and `load` in percent), `ram` (`free`, `total`), `mhz`, `network`, `heat`. Else `null`. |
| `peers` | Only with `load=1`: each device heard from lately, `address`, `name`, `received`, `sent`, and `you` for the asker. |
| `clock`, `date` | The console's time and date as it writes them. |
| `nand_access`, `nand_locked` | Whether NAND access is on, and whether this request lacks the NAND PIN. |
| `titles` | How many titles the console has listed so far, or `null` before it has listed any. |
| `gamecard` | `{"id","name"}` of the title in the game card slot, or `null`. |
| `log` | The newest important log line as `time`, `type`, `text`, or `null`. |
| `when_done` | The plan: `nothing`, `exit`, `restart` or `power_off`. |
| `ended` | A number that changes whenever the list of finished jobs does. |
| `store` | A number that changes whenever the Store should be asked about again: a game came on Play later or left it, the console read other homebrew apps, a new games table was read, or a check began or ended. |
| `undo` | Whether the undo space is on. |
| `screens` | Present once the app has told whether its screens are lit. |

`types` answers:

```
{"install":".cia,.tik,.3dsx,.nds,.srl,.dsi,.gba,.sav","packages":".cia,.tik","archives":".zip,.7z,.rar","pictures":".bmp,.gif,.jpg,.jpeg,.mpo,.png","hint":".cia, .tik, .3dsx, .nds, .srl, .dsi, .gba or .sav"}
```

`transfers` answers a running upload; `eta` is the whole seconds left, rounded up, and `null` while the total or the speed is not known yet or the job is stalled, `eta_stalled` is `true` once a job with a known `eta` has made no progress for ten seconds, and `false` again when it moves, `step` is what a Store install does now (`download`, `unpack` or `install`) and `null` for other jobs, `share` is the percent done, of the step when there is one, never above 99 while the job runs and `null` while it is not known, `asking` is `true` while the job waits for an answer on the console, which leaves `eta` `null`, `more_steps` is `true` while steps of another kind follow, so that `eta` is the time left of this step alone, `bytes` says whether `done` and `total` are bytes and not items, `device` names another device and is `null` for the asker's own job, `text` is set for installs, `part` is the hidden file beside the target where an upload's bytes collect (`".<name>.kgb-part"`, or `".~<32 hex>.kgb-part"` when that would pass 255 UTF-16 units) and `null` for other rows, `console_only` is `true` for a job the console started that changes its NAND, which only the console may cancel, `reconnecting` is `true` while a dropped link download waits to try again, `downloading` is `true` while a link install is still saving its file to the card before installing, `needs_seed` is `true` once a `.cia` install's first NCCH header shows it needs a seed to start, and `dsiware` is `{"installed":n,"limit":40}` when a fresh DSiWare install takes the installed count past 40 (and `null` otherwise):

```
[{"id":1,"kind":"upload","job":"upload","phase":"running","name":"/movies/trip.mkv","done":2000000,"total":8000000,"rate":1977664,"eta":4,"eta_stalled":false,"step":null,"share":25,"asking":false,"more_steps":false,"bytes":true,"device":"192.168.1.20","text":null,"part":".trip.mkv.kgb-part","console_only":false,"reconnecting":false,"downloading":false,"needs_seed":false,"dsiware":null}]
```

The same upload ten seconds later, with nothing more received:

```
[{"id":1,"kind":"upload","job":"upload","phase":"running","name":"/movies/trip.mkv","done":2000000,"total":8000000,"rate":173607,"eta":null,"eta_stalled":true,"step":null,"share":25,"asking":false,"more_steps":false,"bytes":true,"device":"192.168.1.20","text":null,"part":".trip.mkv.kgb-part","console_only":false,"reconnecting":false,"downloading":false,"needs_seed":false,"dsiware":null}]
```

The estimate is kept with the job and settles as the job runs: it smooths the speed over about one second at the start and over about twenty seconds after five minutes, however often it is read. `rate` is the average since the job started; a resumed upload counts only what this attempt received.

`kind` groups jobs as `upload`, `download`, `install`, `queued`, `hash`, `check`, `uninstall`, `files` (copy, move, delete, rename, new folder, undo, backup, restore, export and more) or `scan`; `job` is the exact kind, such as `copy`, and for an install `install`, `update` or `downgrade`; `phase` is `waiting`, `running` or `stopping`.

`recent` answers a folder the asker made and an upload of another device that was cancelled. A row from the asker's own address has `own: true`; one from another device has its `device`; one the console started has neither; `undo` names the undo entry of a delete or replace, `tickets: true` stands before it when that entry keeps ticket copies (see [Undo](#undo)), and `ended_at` holds when the row finished in seconds since the Unix epoch or `null` for rows read from an older saved list without one:

```
[{"own":true,"kind":"new_folder","name":"/roms","undo":null,"size":null,"ok":true,"message":"OK","state":"done","ended_at":1797550029},
 {"device":"192.168.1.20","kind":"upload","name":"/movies/trip.mkv","undo":null,"size":8000000,"ok":false,"message":"Cancelled","code":"cancelled","error":"Cancelled","fix":"Try again","state":"cancelled","ended_at":1797550034}]
```

An install that took the installed DSiWare titles past the HOME Menu's 40 is still `ok: true`; its row has `state` `warning`, a `message` such as `DSiWare 41 of 40`, and `dsiware` with the count and the limit. Only the first install of a request to pass 40 carries it, whether the request sent a package, named one on the card or sent links; the later ones of the same request are summed up in one `log` line when the last ends. An install whose package needs a seed to start is likewise `ok: true` with `state` `warning`, `message` `Needs a seed to start`, and `needs_seed: true`. Reinstalling an existing title also adds `save` (`kept` when an SD CIA overwrote in place, `restored` when a downgrade or DSiWare save was backed up and put back, or `backup_kept` when a backup stays on the SD card) and `save_backup` with the backup folder path when a backup was kept without restoring. An install that stopped after the console had deleted the installed version it was to replace has `old_version_gone: true`, whether it failed or was cancelled:

```
{"own":true,"kind":"install","name":"new.cia","job":"install","text":"Installed new 42.58.11","size":9792,"ok":true,"message":"DSiWare 41 of 40","dsiware":{"installed":41,"limit":40},"state":"warning","ended_at":1797550040}
```

`downloads` lists unfinished link downloads kept on the card under `/3ds/kgb/downloads/`, newest first, requiring signed-in access like `transfers`; each row holds `id` (the 32-hex part name), `name`, `link` (without credentials, query or fragment; `***` in it stands for a part that may hold a password, so it may be no address at all), `held` (bytes safely kept for resume), `total` (whole file size in bytes), `size` (bytes freed on the card when deleted), and `resumable` (`true` when the console can resume from its kept or query-free link, `false` until the link is sent again):

```
[{"id":"A1B2C3D4E5F60718293A4B5C6D7E8F90","name":"Harbor Lights.cia","link":"http://192.168.1.20/dl/Harbor%20Lights.cia","held":4194304,"total":16777216,"size":4194448,"resumable":true}]
```

`log` answers, shortened; `seq` is the cursor to pass as `since`, `level` is the level of the console's log screen, and every line in the ring after `since` is returned whatever its own `level` (`key`, `normal` or `verbose`) is:

```
{"seq":5,"level":"normal","lines":[{"time":"23:27:09","key":"file_uploaded","type":"success","level":"key","text":"PUT /notes.txt 11B","values":{"path":"/notes.txt","figures":{"bytes":11,"rate":null,"busy":null}}}]}
```

`cancel` answers `{"cancelled":1,"skipped":0}` for a job it stopped, and `{"cancelled":0,"skipped":1}` for a job only the console may cancel; `screens` and `when_done` answer 204. A plan of `power_off` with no job running answers:

```
{"code":"no_activity","error":"No job running","fix":"Refresh the list"}
```

### Files and folders

These routes take a path on the console's storages in the query `path`, which defaults to `/`. A `path` in a NAND folder needs the NAND PIN. `part` refuses a `path` where `PUT /{path}` would be refused, as [Refusals of changes](#refusals-of-changes) lists; `extract` refuses its archive as `COPY` refuses a source, and its new folder as a change.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/ls` | `path` | Lists a folder. | 200, `{"path","read_only","entries"}`, each entry `name`, `dir`, `size`, `mtime`, and `unreadable` or `icons` when they apply | 400 `invalid_path`; 404 `not_found`; 409 `not_a_folder` for a file. |
| `GET /:api/tree` | `path`; `depth={n}` levels below it, at most 32 and 32 by default | Walks a folder, parents before their children. | 200, `application/x-ndjson`, one object per line | 400 `invalid_path`; 400 `invalid_depth`; 404 `not_found`. A line has `unreadable: true` for a file the network never sends; a folder that cannot be read gives a line with the error object's fields. A walk from the root lists the storage folders that are open but does not enter them; ask for one by its own `path`. |
| `GET /:api/hash` | `path`; `algo=crc32` or `sha256`, both when absent | Reads a file through once and reports its checksums, as a job. | 200, `{"path","size","crc32","sha256"}` | 400 `invalid_path`; 400 `unknown_algorithm`; 404 `not_found`; 409 `not_a_file` for a folder; 409 `cancelled` when the job is cancelled. |
| `POST /:api/extract` | `path` of a ZIP, 7z or RAR archive, required | Unpacks the archive into a new folder named after it, beside it, and keeps the archive, as Extract in Files does with its default choices; a job. | 202, `{"queued":true}` | 400 `missing_path`; 400 `invalid_path`; 403 `undo_private` for an archive in the undo space or one whose new folder would be it; 404 `not_found`; 409 `not_a_file` for a folder; 415 `not_an_archive`, `archive_damaged`, `archive_encrypted`, `archive_multi_part` or `archive_unsupported`; 413 `archive_too_large`, with a `detail` that names the advised size, for an archive this console cannot unpack; 409 `exists` when the new folder's name is taken; 507 `storage_full` when the contents do not fit, after the oldest undo entries are cleared; 503 `no_thread`; refusals of changes below. |
| `GET /:api/part` | `path` of an upload; `size={n}` of the whole file; optional `X-KGB-Upload` header | Tells how many bytes the console holds of a paused upload to `path`, and changes nothing. | 200, `{"received":n}`, with `"keyboard_open":true` while the [system keyboard](#refusals-of-changes) is open and with `X-KGB-Upload` when a held upload matches (0 when no upload holds the path; a file of the part's name that no upload holds stays as it is) | 400 `missing_path`; 400 `invalid_path`; 400 `invalid_header`; 409 `upload_running` ("upload still running") while another upload or job holds `path`, another spelling a card may take for the same name, or an overlapping folder, or while another upload is paused there; 416 `resume_mismatch` when `size` disagrees with the held upload's total; refusals of changes below. |
| `POST /:api/part` | `path` of an upload; `size={n}` of the whole file; optional `X-KGB-Upload` header | Tells the same before an upload goes on: ends the asker's own upload of `path` that still runs, waits two more minutes for its next part, and gives up an upload that holds nothing. | 200, `{"received":n}`, with `"keyboard_open":true` while the [system keyboard](#refusals-of-changes) is open and with `X-KGB-Upload` when a held upload matches (0 when no upload holds the path; a file of the part's name that no upload holds stays as it is) | 400 `missing_path`; 400 `invalid_path`; 400 `invalid_header`; 409 `upload_running` ("upload still running") while an upload of another sender or a job holds `path`, another spelling a card may take for the same name, or an overlapping folder, or while another upload is paused there; 416 `resume_mismatch` when `size` disagrees with the held upload's total; refusals of changes below. |
| `DELETE /:api/part` | `path`; optional `X-KGB-Upload` header | Drops the held part and ends a stalled upload of `path`; a file of the part's name that no upload holds stays as it is. | 204 | 400 `missing_path`; 400 `invalid_path`; 400 `invalid_header`; 409 `upload_running` ("upload still running") while another upload or job holds `path`, another spelling a card may take for the same name, or an overlapping folder, or while another upload or spelling is paused there without matching `X-KGB-Upload` (or matching address for an upload started without `X-KGB-Upload`); refusals of changes below. |

`ls` of the root lists the storage folders that are open now first, with `read_only: true`, then the card's own entries:

```
{"path":"/","read_only":false,"entries":[{"name":"!saves","dir":true,"read_only":true},{"name":"roms","dir":true,"size":0,"mtime":1797550029},{"name":"notes.txt","dir":false,"size":11,"mtime":1797550029}]}
```

`unreadable: true` marks a file the network never sends, one in NAND that identifies the console. `icons` counts the icons of the games a forwarder title starts, for a game file. `ls` of a file answers:

```
{"code":"not_a_folder","error":"Not a directory","fix":"Check the path"}
```

`tree` answers, a line each:

```
{"path":"/","dir":true}
{"path":"/notes.txt","size":11}
{"path":"/roms","dir":true}
{"path":"/roms/Star Racer.nds","size":3}
```

`hash` answers:

```
{"path":"/notes.txt","size":11,"crc32":"0d4a1185","sha256":"b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"}
```

`part` answers `{"received":5}` after five bytes of a ranged upload arrived.

`extract` answers `{"queued":true}` and the job shows in `transfers` as `"job":"extract"`; `POST /:api/cancel` with its `id` stops it, and a stopped or failed job leaves no half-written file, and no new folder when it finished no file. The job starts at once beside whatever else runs: the console's own Extract, a copy or an install neither holds it back nor refuses it, and it does not wait behind work the console queued after a long delete. A failure found only while unpacking, such as `archive_name_refused` or `archive_checksum`, ends the job in `recent`; the 202 stands. A second request for the same archive answers `exists`, and an archive too large to unpack here answers:

```
{"code":"archive_too_large","error":"Archive directory too large","fix":"Extract it on a computer","detail":"EXTRACT too-large.7z: dictionary 64.0M too big, repack at 16.0M or ZIP"}
```

The sizes in `detail` follow the memory the console has free, and `detail` is English whatever the console's language.

### Titles and power

Titles are the installed games and apps. `id` is the 16 hex digits of the title ID, in any case. `media` is `sd`, `nand` or `gamecard`.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/titles` | `names=1` | Lists the installed titles. | 200, `{"reading","titles"}`; `reading` counts the titles whose files are still being read, and is 0 only once the scan has ended | Nothing of its own. |
| `POST /:api/titles` | `names=1` | Forgets the list, reads every title again and lists them. | 200, `{"reading","titles"}`; `reading` counts the titles whose files are still being read, and is 0 only once the scan has ended | Nothing of its own. |
| `DELETE /:api/titles/{id}` | `media` | Uninstalls a title, as a job. | 204 | 400 `invalid_title_id`; 400 `invalid_media`; 403 `system_not_removed` for system titles; 409 `running_app_delete` for the running app; 404 `unknown_title`; 409 `sweep_running` while the console removes unused tickets. |
| `POST /:api/launch` | `id`; `media` | Starts an installed title by ID; KGB closes. Does not start game files (such as DS or older systems' games). | 202, `{"ok":true}`; `{"ok":true,"waits":"lid"}` when the lid is closed, and the title starts once it opens, if it is still installed | 400 `invalid_title_id`; 400 `invalid_media`; 400 `not_launchable` for anything but a game, an app or DSiWare that was installed; 409 `already_running`; 404 `unknown_title`; 404 `twilight_files_missing` for TWiLight Menu++ when its program is not on the card; 409 `unsaved_text`; 409 `already_closing`; 409 `transfers_running`; and, from the console, `launcher_missing`, `loader_missing`, `titles_unread`, `twilight_missing`, `bootstrap_missing`, `game_path_unwritable`. |
| `POST /:api/backup` | `id` of a game | Backs the game's save up as a job; answers when it ends. | 204 | 400 `invalid_title_id`; 404 `unknown_title` for an id that is not an installed game. |
| `POST /:api/reboot` | none | Restarts the console. | 202, `{"ok":true}` | 409 `unsaved_text`; 409 `already_closing`; 409 `transfers_running`. |
| `POST /:api/poweroff` | none | Turns the console off. | 202, `{"ok":true}` | 409 `unsaved_text`; 409 `already_closing`; 409 `transfers_running`. |

`titles` answers:

```
{"reading":0,"titles":[{"id":"0004000000126300","media":"sd","version":1040,"version_text":"1.1.0","launchable":true,"state":null,"save":true,"size":123456789,"product":"CTR-P-ABCE","name":"Skyglider Resort","region":"USA"}]}
```

| Field | Holds |
|---|---|
| `id`, `media` | The title ID and where it is installed. |
| `version`, `version_text` | The version number and as the console writes it. |
| `launchable`, `save` | Whether `launch` starts it, and whether it keeps a save that `backup` can back up. |
| `state` | For TWiLight Menu++, the one DS-type app whose files KGB knows: `ready` when the program its title starts is on the card, `files_missing` when it is not, `unknown` when the card could not be read. `null` for every other title: nothing was looked for. |
| `size` | Its size in bytes. |
| `product`, `name`, `region` | Its product code, name and region; empty or `null` until its files are read. |
| `starts`, `game_missing` | Only for a forwarder: the game file it starts and whether that file is gone. |

`names=1` is accepted; on the console the list is named as titles are read, whether or not it is set, so use `reading` to see whether names are still coming.

Refusing a system title answers:

```
{"code":"system_not_removed","error":"System titles are not removed","fix":"Choose an installed title"}
```

### Store

The Store has two sections. Homebrew lists the apps of the homebrew table the console keeps, Games the games of its games table. A person marks games to play later, and the filter `play_later` of Games lists the marked ones. A list answers in windows: `first` is the place of the first row to send, from 0, and `count` how many, 1 to 100 and 50 by default. Every parameter may be left out or empty.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/store/homebrew` | `filter`, `category`, `sort`, `desc`, `q`, `first`, `count` | Lists a window of the homebrew apps, as the console last read them. | 200, an object | 400 `invalid_request` with the parameter's name as `detail` for a value it does not take. |
| `GET /:api/store/games` | `filter`, `kind`, `genre`, `copies`, `region`, `sort`, `desc`, `q`, `first`, `count` | Lists a window of the games, under Play later with or without a games table. | 200, an object | 400 `invalid_request` with the parameter's name as `detail` for a value it does not take; 412 `file_changed` when the table is replaced meanwhile. |
| `POST /:api/play_later` | `id` | Adds a game of the table to Play later, under the table's name. | 200, `{"listed":true,"added":1797550029}`; a game on the list already keeps its first `added` | 400 `invalid_title_id`; 409 `play_later_installed` for an installed title; 404 `not_in_games_table`; 409 `play_later_full` for more than 300 games. |
| `DELETE /:api/play_later` | `id` | Takes a title off Play later. | 200, `{"listed":false}`, also when it was not on it | 400 `invalid_title_id`. |

| Parameter | Takes |
|---|---|
| `filter` | `all`, the default, or `installed`. For games also `not_installed` or `play_later`, for homebrew also `updates`, `new` or `essentials`. |
| `category` | A category of the homebrew table, such as `game`; every category without it. |
| `kind` | `game`, `dsiware`, `virtual_console` or `demo`; every kind without it. |
| `genre` | `action`, `adventure`, `arcade`, `board`, `communication`, `education`, `fighting`, `lifestyle`, `multiplayer`, `music`, `party`, `platformer`, `puzzle`, `racing`, `rpg`, `shooter`, `simulation`, `sports`, `strategy`, `training` or `utility`; every genre without it. |
| `copies` | `one`, the default, for one copy of a game sold in several regions: the installed one, else the one on Play later, else as `region` says. `all` for every copy. Under Play later each marked copy is a row. |
| `region` | Whose copy a game's one row shows first: `console`, the default, for the console's own region, `USA`, `EUR` or `JPN`. Without such a copy it is the region-free one, else the first there is of `USA`, `EUR` and `JPN`, else the first in the table. |
| `sort` | For homebrew `stars`, the default, `name` or `newest`. For games `name`, the default, `publisher` or `released`, and under Play later also `added`, its default. Rows without the value come last. |
| `desc` | `1` for the last first, `0` for the first first. By default `name` and `publisher` run from A to Z, `released`, `added` and `newest` from the newest, `stars` from the most. |
| `q` | Words that must each be in the name, or in a game's publisher or an app's author, whatever their case and accents; the first 64 characters count. |

`store/games` answers:

```
{"state":"current","table":true,"total":7637,"matched":1,"counts":{"all":1,"installed":0,"not_installed":1,"play_later":0},"first":0,"games":[{"id":"0004000000126300","name":"Skyglider Resort","publisher":"Brindle Works","released":"2012-11-01","year":2012,"kind":"game","platform":"card_download","genres":["sports"],"languages":["EN","JA"],"region":"USA","product":"CTR-P-ABCE","installed":false,"listed":false}]}
```

| Field | Holds |
|---|---|
| `state` | How the last check of the table went: `current`, `never`, `checking` or `failed`. |
| `table` | Whether there is a table to list; without one the games are empty, and Play later still lists its games. |
| `total`, `matched` | The rows of the whole table, and those the filters and the search keep. |
| `counts` | How many rows each `filter` would keep under the other choices; for `play_later`, always how many games are marked. |
| `first` | The place asked for. |
| `released`, `year` | The release day as `YYYY-MM-DD` and its year, or `null`. |
| `platform` | `card`, `download`, `card_download`, or the older system of a Virtual Console game, such as `nes`; `null` when the table does not say. |
| `region`, `product` | The region its product code names, such as `EUR`, or `null`, and the product code or nothing. |
| `installed` | Whether this title is installed; a game card in the slot does not count. |
| `listed` | Whether it is on Play later. |

Under Play later a row has two more fields: `added`, when it came on the list, and `found`, whether the table has the title. A title the table lacks shows the name kept when it was added, and `null` or nothing for the table's facts.

`store/homebrew` answers:

```
{"state":"current","table":true,"total":421,"matched":1,"counts":{"all":1,"installed":1,"updates":1,"new":0,"essentials":0},"categories":[{"name":"save-tool","apps":1},{"name":"utility","apps":1}],"first":0,"apps":[{"key":"0123456789abcdef0123456789abcdef","name":"Ferry Backup","author":"Dara Quill","version":"v2.4.1","installed":"2.3.0","installed_from":"title","standing_from":"title","released":"2026-08-03","stars":211,"licence":"GPL-3.0","categories":["utility","save-tool"],"standing":"update","state":null,"title":"000400000F7A0100","file":null,"told_by":"title","description":"Backs up save data."}]}
```

| Field | Holds |
|---|---|
| `state` | How the last check of the homebrew table went: `current`, `never`, `checking` or `failed`; `loading` until the console has read its apps. |
| `table` | Whether there is a table to list; without one the apps are empty. |
| `total`, `matched` | The apps of the whole table, and those the filter, the category and the search keep. |
| `counts` | How many apps each `filter` would keep under the other choices. While `state` is `loading` these numbers, `total` and `matched` are not known yet and stand as 0. |
| `categories` | Each category of the apps the filter and the search keep, and how many of them it has. |
| `first` | The place asked for. |
| `key` | The app's name in the table: 32 hex digits that stay with it. |
| `version`, `installed` | The newest version, and the installed one, or `null` when it cannot be told. |
| `installed_from`, `standing_from` | What tells `installed`, and what tells `standing`: `title` for the installed title, `file` for the app's file or the program that runs, `record` for KGB's own record where nothing on the console tells it, or `null` when the app is not installed. |
| `released`, `stars` | The day of the newest version as `YYYY-MM-DD`, and its stars on GitHub, or `null`. |
| `standing` | `update` when a newer version is out, `installed`, `new` for an app that joined the store in the last 30 days, or `absent`. |
| `state` | For an app that comes as a DS-type title, as read from the console: `ready`; `title_missing` when its files are on the card and its title is not installed; `files_missing` when its title is installed and the program it starts is not on the card; `unknown` when the card could not be read for that program. `null` for every other app, and for an installed one whose files KGB does not know. |
| `title`, `file` | The installed title's ID and the file on the card that show the app is here, or `null`. |
| `told_by` | Which of `title` and `file` is the copy that `installed` and `standing` are about, for an app that is here as both: `title` or `file`. `null` when the app is not installed, and when only the program that runs tells of it. |

An installed title counts for an app of the table that has its title ID, unless the table states the name of the app's package and the title's name is unlike it and the app's. When several apps are left, it counts for one of them: the app that has its name; else, of the apps whose newest version is not below the installed one, the app that its name resembles, or the first in the table.

The homebrew launcher at `/boot.3dsx` counts for the app that its name and author tell. It is `installed` when it is the very file the table lists, whatever version that file states; any other file is compared by the version in its name.

### Backups

A backup is a copy of a game's save, kept on the card.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/backups` | `id` of a game | Lists the game's backups, newest first. | 200, `{"backups":[...]}` | 400 `invalid_title_id`; 404 `unknown_title`. |
| `GET /:api/backups/zip` | `id` of a game; `stamp` of a backup | Sends one backup as a ZIP, as a job. | 200, `application/zip`, with `Content-Disposition: attachment` | 400 `invalid_title_id`; 404 `unknown_title`; 404 `not_found` for a `stamp` that names no backup or is missing; 415 `backup_damaged` for a damaged one. |

`backups` answers:

```
{"backups":[{"stamp":"20261217-232709","made":1797550029,"when":"12/17/2026 23:27","size":4,"kind":"3ds","origin":"manual","kept":false}]}
```

`stamp` is the backup's name, to pass to `zip`; `when` follows the console's date and time settings; `kind` and `origin` are words, absent for a backup made by something that left no note; `kept` says whether the console keeps it from being replaced.

### Undo

A delete or a replace moves what it removes to the undo space, and answers with the header `X-Undo`, the number of the undo entry. The space has a size set in Settings. When the console deletes unused tickets, it keeps a copy of each in an entry of its own; restoring that entry installs them again, and only the console forgets it.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/undo` | none | Lists the entries, newest first, with the space's `size` and `used` bytes. | 200, an object | Nothing of its own. |
| `POST /:api/undo/restore` | `id` of an entry, or `folder` of a path | Puts an entry back, or the newest entry of a folder; a job. | 200, `{"id","restored","missing","failed","kept"}` | 400 `invalid_undo_id` for a missing or non-number `id`; 400 `invalid_path` for a `folder`; 404 `undo_gone` for an entry that is no longer there. |
| `POST /:api/undo/forget` | `id` | Deletes an entry forever; a job. | 200, `{"id","bytes"}` | 400 `invalid_undo_id`; 404 `undo_gone`; 403 `undo_holds_tickets` for an entry that keeps ticket copies. |

`undo` answers, after `notes.txt` was deleted; `tickets` counts the ticket copies an entry keeps, an item's `kind` is `deleted`, `replaced`, `moved` or `ticket`, and `to` is where a moved item went:

```
{"size":134217728,"used":11,"entries":[{"id":1,"when":1797550029,"bytes":11,"tickets":0,"items":[{"kind":"deleted","path":"/notes.txt","to":null,"dir":false,"bytes":11}]}]}
```

`restore` with `id` answers, and a second try answers `undo_gone`:

```
{"id":1,"restored":[{"path":"/notes.txt","at":"/notes.txt"}],"missing":[],"failed":[],"kept":null}
{"code":"undo_gone","error":"No longer in the undo space","fix":"Refresh the list"}
```

`restored` lists each item as `path`, where it was, and `at`, where it is now: there, or beside it with a number when the name was taken (long names are cut on a whole character to at most 255 UTF-16 units with their extension kept, or cut whole with the number last when the extension leaves no room, as Keep both does); `missing` lists the paths no longer in the space; `failed` lists items that stay in the space, each with its `path` and the error object's fields; `kept` is the number of the entry that keeps the files the restored items replaced, or `null`. With `folder` the answer has `"id":null`, and when the folder has nothing to bring back it is `{"restored":[]}`. `forget` answers `{"id":3,"bytes":11}`.

An entry of ticket copies lists each ticket as an item named after its title ID; the console's own job that made it shows in `recent` with `tickets: true`:

```
{"id":2,"when":1797567746,"bytes":4,"tickets":1,"items":[{"kind":"ticket","path":"0004000000194F00.tik","to":null,"dir":false,"bytes":4}]}
{"kind":"delete","name":"Unused tickets","tickets":true,"undo":2,"size":1,"ok":true,"message":"OK","state":"done","ended_at":1797567746}
```

Restoring it installs each ticket the console lacks; a ticket already there counts as restored when it is the same record. A ticket stays in the entry, and in `failed`, with `ticket_differs` when a different ticket with its ID is on the console, or with `ticket_not_installed` when the console does not list it after installing. `forget` refuses such an entry:

```
{"code":"undo_holds_tickets","error":"Holds copies of deleted tickets","fix":"Do it on the console"}
```

### Install

A package sent to the console installs as it arrives. `.cia` and `.tik` install the title. `.3dsx`, DS and GBA files and `.sav` files are stored where their launcher looks for them, and answer `{"ok":true,"path":"/3ds/tool.3dsx"}`. The installs and what each file type becomes are listed in `README.md`.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `POST /:api/install` | `path` and `delete=1`; or links as `url` queries, as `url` form fields, or as lines of text in the body, at most 128 of at most 1023 bytes each | Queues a package that is on the card, or the packages the links name. A package that waits or runs already is not queued again and answers the same. | 202, `{"queued":true}` for `path`, with `"dsiware":{"installed":n,"limit":40}` and/or `"needs_seed":true` when they apply; for links, `{"queued":n,"links":[...]}` | For `path`: 400 `invalid_path`; 404 `not_found`; 403 `undo_private` for a path in the undo space, with `delete=1` or without; 415 `install_needs_file` for a folder; 415 `unsupported_package`; 403 `unsigned_release`; 403 `release_signature_wrong`; 409 `installs_waiting` while 128 such packages wait or run; 409 `already_running` for `delete=1` on a package that waits or runs without it; and the refusals of a change when `delete=1`, of a copy when not. For links: 400 with the first link's code when none queued, `missing_link`, `too_many_links`, `links_waiting`. |
| `PUT /:api/install/{name}` | The package as the body; `Content-Length`; for a ranged upload, `Content-Range: bytes S-E/T` and optional `X-KGB-Upload` | Installs the package named `name` as it arrives, or stores a `.3dsx` or game file. | 201, `{"ok":true,"title","media"}`, with `"dsiware":{"installed":n,"limit":40}` when the install took the installed DSiWare titles past the HOME Menu's 40 and `"needs_seed":true` when the package needs a seed to start; or `{"ok":true,"path"}`; 202 `{"received":n}` with `X-KGB-Upload` for a part; 202 `{"queued":true,"position":n}` (with `"dsiware"` and/or `"needs_seed":true` when known) when it is spooled behind another install, or while the console removes unused tickets | 400 `missing_install_name`; 400 `invalid_path`; 400 `invalid_content_range`; 400 `invalid_header`; 415 `invalid_cia_header`, `invalid_package_size`, `package_header_large`, `missing_package_title` or `unsupported_package` for a package the console cannot read; 403 `unsigned_release`, `release_signature_wrong`, `system_not_installed`; 409 `upload_in_progress` (running or paused on `name` or another spelling a card may take for the same name), `running_app_replace`, `same_version`, `battery_critical`, `needs_new_console`; 416 `resume_mismatch`; 400 `missing_file_stem`; 409 `exists` for a `.3dsx` or game file whose name is taken; 507 `sd_full`, `nand_full`, `spool_full`. |
| `GET /:api/install/{name}` | optional `size={n}`; optional `X-KGB-Upload` header | Tells how many bytes of a paused upload of `name` the console holds, and changes nothing. | 200, `{"received":n}`, with `"keyboard_open":true` while the [system keyboard](#refusals-of-changes) is open and with `X-KGB-Upload` when a held upload matches (0 when no active upload holds it) | 400 `missing_install_name`; 400 `invalid_header`; 409 `upload_running` ("upload still running", also when another upload or spelling is running or paused); 416 `resume_mismatch` when `size` disagrees with the held upload's total. |
| `POST /:api/install/{name}` | optional `size={n}`; optional `X-KGB-Upload` header | Tells the same before an upload goes on: ends the asker's own upload of `name` that still runs, waits two more minutes for its next part, and gives up an upload that holds nothing. | 200, `{"received":n}`, with `"keyboard_open":true` while the [system keyboard](#refusals-of-changes) is open and with `X-KGB-Upload` when a held upload matches (0 when no active upload holds it) | 400 `missing_install_name`; 400 `invalid_header`; 409 `upload_running` ("upload still running", also when another sender's upload or another spelling is running or paused); 416 `resume_mismatch` when `size` disagrees with the held upload's total. |
| `DELETE /:api/install/{name}` | optional `X-KGB-Upload` header | Drops what is held of a ranged upload of `name` and ends it. | 204 | 400 `missing_install_name`; 400 `invalid_header`; 409 `upload_running` ("upload still running", also when another upload or spelling is running or paused without matching `X-KGB-Upload`, or matching address for one started without `X-KGB-Upload`). |

`PUT` answers a `.cia` that installed, with `"restarting":true` added when it replaced KGB itself and the app restarts, `"save"` (`"kept"`, `"restored"`, or `"backup_kept"`) when an installed title's save was handled, and `"save_backup"` with the SD backup path when a backup stays un-restored:

```
{"ok":true,"title":"0004000000055D00","media":"sd"}
```

The HOME Menu shows at most 40 DSiWare titles. An install that takes the installed ones past 40 is not refused; it answers with the count, here for the 41st. A package whose first NCCH header marks it as needing a seed likewise answers with `"needs_seed":true`, reports it on `transfers` once that header arrives, and records a `warning` row in `recent` and a `log` line:

```
{"ok":true,"title":"0004800400001028","media":"nand","dsiware":{"installed":41,"limit":40}}
```

While the console removes unused tickets, no install starts, and none is refused for it. A `PUT` sent meanwhile is taken whole into the spool and answers 202 with its place in the queue (plus `"dsiware"` or `"needs_seed":true` when known), where a free console would answer 201; the last range of a ranged install answers the same. `POST /:api/install` answers its usual 202. Each waits in `transfers` as a `queued` row in phase `waiting`, installs in order when the removal ends, and shows its end in `recent`. Here the answer, then the waiting row:

```
{"queued":true,"position":1}
```

```
{"id":2,"kind":"queued","job":"queued","phase":"waiting","name":"new.cia","done":0,"total":9792,"rate":0,"eta":null,"eta_stalled":false,"step":null,"share":0,"asking":false,"more_steps":false,"bytes":true,"device":null,"text":null,"part":null,"console_only":false,"reconnecting":false,"downloading":false,"needs_seed":false,"dsiware":null}
```

A package that is not one answers:

```
{"code":"invalid_cia_header","error":"Invalid CIA header","fix":"Check the package file"}
```

A ranged install sends `Content-Range: bytes 0-99999/208768` (and optionally `X-KGB-Upload`, as `PUT /{path}` uses), then the next range from the `received` the console answered, and so on; the last range answers 201. After a break, `GET /:api/install/{name}` says where to go on. A package of KGB itself, whether KGB runs as its installed title or as a `.3dsx`, is refused with `unsigned_release` unless the request carries the release's `version.txt` line in `X-KGB-Release` and its signature, in base64, in `X-KGB-Signature`. The line must name the package's own version (`release_mismatch`) and a newer one than the running KGB (`release_not_newer`); an older or unsigned build installs only by a press at the console, from the SD card, and the same press from the web page's screens is refused.

`POST /:api/install` with links answers 202 even when some links are refused, one verdict per link in order; a link that was refused carries the error object's fields. Each `link` is written without a user name, password, query or fragment, here and in `recent` and `log`:

```
{"queued":1,"links":[{"link":"http://files.example.com/a.cia","queued":true}]}
```

When no link was queued, the answer has the status of the first refusal and that refusal's fields beside `links`:

```
{"queued":0,"links":[{"link":"ftp://files.example.com/a.cia","queued":false,"code":"link_unsupported","error":"Link is not http or https","fix":"Check the link"}],"code":"link_unsupported","error":"Link is not http or https","fix":"Check the link"}
```

A line without a scheme is taken as `http://`. A form body with `Content-Type: application/x-www-form-urlencoded` takes its `url` fields; any other body is lines of text. A link to the console itself, one with `ftp` or another scheme, and one with a user name or password are refused; a link that redirects to one with a user name or password fails with `link_credentials` in `recent`. The console fetches each queued link itself, and the fetch shows in `transfers`. A link install over an existing program whose replace set-aside cannot exist fails with `path_too_long` (400) before anything is received or freed, as an upload or an editor save on the console does. The link `http://user:pin@files.example.com/a.cia?token=x` alone answers 400:

```
{"queued":0,"links":[{"link":"http://files.example.com/a.cia","queued":false,"code":"link_credentials","error":"Links with a user name or password are not supported","fix":"Check the link"}],"code":"link_credentials","error":"Links with a user name or password are not supported","fix":"Check the link"}
```

An answered `link` leaves out the query, the fragment and credentials, and `***` stands for a part that may hold a password: `https://user:pa/ss@files.example.com/a.cia` answers with `https://***@files.example.com/a.cia`. A query is also left out where its `?` is typed as `%3F` or in its full-width form, and where `&`, `%26` or `%23` stands before a `name=`. Where the host may be the start of a token, as in `https://to/ken@files.example.com`, a `name` that would be the host is `***@files.example.com`, or `***` when no readable host follows the `@`, and a message says `***` for the host.

### Web page theme

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `POST /:api/web_theme` | `value`: `browser`, `dark`, `light`, `gruvbox`, `catppuccin`, `winamp`, `contrast` or `balatro` | Sets the theme of the served web pages and keeps it in the settings. The only setting the API changes. | 204 | 400 `invalid_request` for another `value`, with any other query key ignored. |

`hacker`, the old name of `winamp`, is still accepted.

### Screen mirror

The web page watches the console's screens and presses its buttons through these three routes. They are internal to the page: the picture is a binary format the page's own script reads. They need the header `X-Requested-With` with any value, and at most two pages watch at once.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/remote/frame` | `w={n}`, the page's number, not zero; `since={n}`, the number of the last picture it has, 0 by default | Waits about two seconds for a picture newer than `since` and sends what changed. | 200, `application/octet-stream`, the picture; 204 when nothing newer came | 400 `invalid_request` for a missing, zero or non-numeric `w` or `since`; 403 `cross_site` without `X-Requested-With`; 503 `remote_busy` when two pages watch already. |
| `DELETE /:api/remote/frame` | `w` | Ends the page's watching and its waiting question. | 204 | 400 `invalid_request`; 403 `cross_site`. |
| `POST /:api/remote/input` | `w`; the body is lines of text, at most 1024 bytes and 64 lines | Presses buttons, touches the bottom screen and moves the Circle Pad, as the page's keys do. | 204 | 400 `invalid_request` for a line it cannot read; 413 `too_large`; 403 `cross_site`; 409 `remote_not_watching` for a page that is not watching; 409 `console_only`, with `detail` saying why: `nand_keys`, `typing`, `button_test` or `scanning`; 409 `touch_held`; 503 `presses_waiting`. |

A picture starts with nine bytes: the version (1), flags, the tab slide, the number of watchers, the picture's number as a 32-bit little-endian integer, and a code for what only the console may press; the screens' changed spans follow. A client that wants a picture needs the page's own decoder.

A press line is `seq kind arguments ms`, separated by spaces: `seq` counts up from 1 and `ms` never goes down within a body. The kinds are `d KEY` and `u KEY` to press and release a key, `t X Y` to touch at a pixel of the 320 by 240 screen, `l` to lift the finger, `c X Y` for the Circle Pad, each between -156 and 156, and `k` to keep alive. The keys are `A`, `B`, `X`, `Y`, `L`, `R`, `ZL`, `ZR`, `START`, `SELECT`, `UP`, `DOWN`, `LEFT` and `RIGHT`. For example `3 d A 0` and then `4 u A 120`. Without a watching page `input` answers:

```
{"code":"remote_not_watching","error":"This page does not watch the screens","fix":"Reload the page"}
```

### Sign-in

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `POST /:api/session` | The form body `pin={PIN}`, or `nand_pin={PIN}` for the NAND realm | Signs in and sets the session cookie. Needs no PIN in the request; takes it from the body (spaces ignored). | 204 with `Set-Cookie` | 401 `unauthorized` for a missing or wrong PIN; 401 `pin_expired` for a PIN of the last five minutes, one shown before Sign out all, or a page PIN set by hand in an older version; 401 `nand_pin_needed` for a `nand_pin` that is wrong; 429 `too_many_tries`. |
| `POST /:api/session/end` | none | Signs out the sessions of the cookies the request carries. | 204, clearing `Set-Cookie` headers | Nothing; it needs no PIN. |

Both answers are described under [Signing in](#signing-in). A wrong PIN, an expired PIN, and a held address answer:

```
{"code":"unauthorized","error":"Authentication required","fix":"Sign in with the app password as password, any user name"}
{"code":"pin_expired","error":"PIN expired","fix":"Enter the PIN shown now, or use the app password"}
{"code":"too_many_tries","error":"Too many wrong PINs","fix":"Try again later"}
```

### Debug

These routes exist only while debug is on in Settings; with it off each answers 404 `unknown_endpoint` as if it were not there. They measure speed and set the socket tuning. A request that carries the header `X-Unlisted` is kept out of the list of jobs while debug is on.

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `GET /:api/debug/zeros` | `size={n}` bytes, at most 1 GiB | Sends zeros and reads nothing: the network's speed alone. | 200, `application/octet-stream`, `Content-Length: n` | 400 `invalid_size` for a missing, non-numeric or too large `size`. |
| `PUT /:api/debug/null` | Any body | Reads the body and stores nothing. | 200, `{"bytes","ms"}` | Nothing of its own. |
| `GET /:api/debug/tune` | none | Reports the socket pacing, its counters, and the kept and default pacing. | 200, an object | Nothing of its own. |
| `POST /:api/debug/tune` | The pacing keys below; `keep`, with any value, to save them to the settings; `defaults`, with any value, to go back to the measured defaults and save those | Changes the pacing, then reports it as `GET /:api/debug/tune` does. | 200, an object | 400 `invalid_size` for a number out of range; 400 `invalid_request` for a word that is not one of the choices; 409 `not_adjustable` where the console cannot change them, or for a save while plain sockets stand in for sized ones that failed, unless it names a size other than 0 or all of `socket`, `receive` and `send`. |
| `POST /:api/debug/card` | `size={n}` bytes, at most 256 MiB | Writes `n` bytes to the SD card, reads them back and removes them, as a job. | 200, `{"bytes","write_ms","read_ms"}` | 400 `invalid_size`; 507 `sd_full` when the card has no more room than `size`. |
| `POST /:api/debug/internet` | `url` of a public https file, by default one 25 MB file on `speed.cloudflare.com`; `check=on` to check the server's certificate against Mozilla's roots | Downloads with the console's own HTTPS client until 64 MiB or a time limit, drops the bytes and reports how long it took. With `check=on` it times an unchecked handshake, then a checked one that searches the certificate's path to a root, then a checked one of the same site again, which skips that search, then downloads checked. | 200, `{"url","bytes","first_ms","ms"}`, plus `"handshake_ms"`, `"checked_handshake_ms"` and `"repeated_handshake_ms"` with `check=on` | 400 `invalid_request` for a `url` that is not https or names a local, numeric or credentialed host; and the fetch's own failure code, such as `host_not_found`, `connect_failed`, `secure_failed`, or with `check=on` a certificate code (`old_security`, `not_encrypted`, `unknown_authority`, `certificate_wrong_name`, `certificate_expired`, `certificate_unsupported`, `certificate_signature_wrong`, `no_certificate`, `certificate_changed`). |
| `GET /:api/debug/speed` | none | Serves the page that runs these tests. | 200, `text/html` | Nothing of its own. |

While debug is on, `GET /:api/titles` answers one field more for each title. It is not yet confirmed on a console:

| Field | Holds |
|---|---|
| `on_home` | For an installed DS-type app, whether the HOME Menu's own list of icons has it: `yes`, `no`, or `unknown` when the list was not read. `null` for every other title. KGB reads that list from system memory at the end of a title scan, and only while debug is on. |

The pacing keys of `tune`:

| Key | Holds |
|---|---|
| `read`, `write` | The most bytes of one socket call, 1 to 1048576. |
| `read_pause`, `write_pause` | Milliseconds to pause between calls, 0 to 100. |
| `socket`, `receive`, `send` | Socket buffer sizes in bytes, 0 for the system's or 8192 to 65535. |
| `wait` | `poll` or `block`. |
| `pause_on` | `both`, `short` or `empty`. |
| `queue` | Blocks that may wait for the card during an upload, 1 to 14. |
| `rest` | The longest rest of the poller in microseconds, 0 to 8000. |
| `clock` | `auto` or `full`, the processor speed. |
| `socket_service` | The network service's memory in bytes, 131072 to 4194304 in steps of 4096; a value saves to the settings and takes effect when the app next starts. |

`GET /:api/debug/tune` answers, shortened:

```
{"read":4294967295,"write":4294967295,"read_pause":0,"write_pause":0,"socket":0,"receive":49152,"send":32768,"wait":"poll","pause_on":"both","queue":7,"rest":1000,"clock":"auto","rcvbuf":0,"sndbuf":0,"reads":162,"read_waits":12,"writes":129,"write_waits":0,"rx":5,"tx":5,"clock_mhz":0,"restarting":false,"socket_service":4194304,"radio":{"hold":"off","exclusive":"?","state":"?","scan":"?","streetpass":"?","spotpass":"?","shop":"?","friends":"?"},"kept":{"read":131072,"write":131072,"read_pause":16,"write_pause":0,"socket":32768,"receive":49152,"send":32768,"wait":"poll","pause_on":"both","queue":7,"rest":1000,"clock":"auto"},"defaults":{"read":131072,"write":131072,"read_pause":16,"write_pause":0,"socket":32768,"receive":49152,"send":32768,"wait":"poll","pause_on":"both","queue":7,"rest":1000,"clock":"auto"}}
```

`read` to `clock` are the pacing in force: where the system refused the sizes asked for, that of plain sockets, with sizes of 0. Changing another value there leaves the sizes asked for, and the next listener tries them again; once it gets them, `queue`, `rest` and `clock` stay as set and the other values are the measured ones. `kept` is what the settings keep and `defaults` what the app measured; `reads`, `read_waits`, `writes` and `write_waits` count socket calls and how many had to wait, and are reset by every change. On the stand-in the sizes are unlimited and the radio is unknown, so a console's numbers differ.

`PUT /:api/debug/null`, `POST /:api/debug/card` and `GET /:api/debug/zeros` answer `{"bytes":5,"ms":0}`, `{"bytes":1000,"write_ms":5,"read_ms":0}` and the bytes. On a failed fetch `internet` answers the fetch's own cause: a refused handshake answers 502 `secure_failed`; with `check=on`, a chain that sends an authority limited by name answers 502 `certificate_unsupported` with detail `NameConstraints`, and a distrusted root's leaf answers 502 `unknown_authority` with detail `Distrusted`:

```
{"code":"secure_failed","error":"Secure connection failed","fix":"Try again later"}
{"code":"certificate_unsupported","error":"Certificate not supported","fix":"Report it if it lasts","detail":"NameConstraints"}
{"code":"unknown_authority","error":"Unknown certificate authority","fix":"Check the Wi-Fi settings","detail":"Distrusted"}
```

## Files and WebDAV

Every path that does not start with `/:api/` is a path on the console's storages. A WebDAV client, a browser and `curl` all work with it. The root is the SD card. Four folders at the root, whose names start with `!`, lead to other storages:

| Folder | Holds |
|---|---|
| `/!saves` | The save data of the installed games. Read only; a save changes only by restoring a backup on the console. |
| `/!card` | The game card in the slot. Read only; the folder answers 404 while no card is inserted. |
| `/!ctrnand` | The console's own NAND. Read only, and open only as [The NAND PIN](#the-nand-pin) says. |
| `/!twlnand` | The memory of DSiWare and DSi mode. Read only, and open only as [The NAND PIN](#the-nand-pin) says. |

`GET` and `HEAD` read. A method that changes a path is refused first in the places listed under [Refusals of changes](#refusals-of-changes).

| Route | Query and body | What it does | Answers | Refuses and fails with |
|---|---|---|---|---|
| `OPTIONS /{path}` | none | Tells the methods the server takes. | 200 with `DAV: 1, 2`, `MS-Author-Via: DAV` and `Allow` | Nothing of its own. |
| `GET /{path}` | `dl=1` for `Content-Disposition: attachment`; `Range`, `If-Range`, `If-None-Match` and `If-Modified-Since` headers | Sends a file, or the entries of a folder as `ls` writes them; a browser that accepts `text/html` gets the web page for a folder. | 200, 206 for a range, 304; 416 for a range past the end | 404 `not_found`; 404 `web_disabled` for the page while the web page is off; 416 `range_not_satisfiable`. |
| `HEAD /{path}` | `Range`, `If-Range`, `If-None-Match` and `If-Modified-Since` headers | Answers the headers `GET` would, with no body. | 200, 206 for a range, 304; 416 for a range past the end | 404 `not_found`; 404 `web_disabled` for a folder asked as a page while the web page is off; 416 `range_not_satisfiable`. |
| `PUT /{path}` | The file as the body; optional `Content-Range: bytes S-E/T`, `X-KGB-Upload`, `If-Match`, `If-None-Match: *` | Stores a file, replacing one of that name, which goes to the undo space. | 201 for a new file, 204 for a replaced one, with `X-Undo` when something went to undo; 202 `{"received":n}` with `X-KGB-Upload` for a part | 400 `invalid_path`; 400 `path_too_long` (also before anything is received or freed when the part or a replace's set-aside cannot exist); 400 `invalid_content_range`; 400 `invalid_header`; 409 `parent_missing`; 409 `destination_is_folder`; 409 `upload_in_progress` (while another upload or job holds `path`, its part file, another spelling a card may take for the same name, or an overlapping folder, or while another upload is paused there); 412 `destination_exists` for `If-None-Match: *` on a file that exists; 412 `file_changed` for an `If-Match` that does not match; 413 `fat_limit`; 416 `resume_mismatch`; 507 `sd_full`; 507 `storage_full` when the card is too full to keep the replaced file for undo; and the refusals of changes below. |
| `DELETE /{path}` | none | Deletes a file or a folder with what is inside it; it goes to the undo space. | 204 with `X-Undo` | 404 `not_found`; 409 `upload_running` when a running or paused upload or job holds `path`, a file inside it, its part file, or an overlapping folder (including another spelling a card may take for the same name); and the refusals of changes below. |
| `MKCOL /{path}` | No body | Makes a folder. | 201 | 405 `collection_exists` when something has that name; 409 `parent_missing`; 415 `collection_body` for a body; and the refusals of changes below. |
| `MOVE /{path}` | `Destination` header; `Overwrite: F` | Moves or renames a file or a folder. | 201 for a new destination, 204 for an overwritten one, with `X-Undo` | 400 `missing_destination`; 400 `invalid_destination`; 400 `path_too_long` when the destination or its spare cannot exist; 502 `other_server` for a destination on another host; 403 `destination_refused` for the root, the same path, or a path inside the other; 404 `not_found`; 409 `upload_running` when a running or paused upload or job holds the source or destination or its part file (including another spelling a card may take for the same name, or inside a folder); 409 `parent_missing`; 412 `destination_exists` with `Overwrite: F`; and the refusals of changes below, for the source and the destination. |
| `COPY /{path}` | `Destination` header; `Overwrite: F`; `Depth: 0` to copy a folder without its contents | Copies a file or a folder. | 201 for a new destination, 204 for an overwritten one, with `X-Undo` | 400 `missing_destination`; 400 `invalid_destination`; 400 `path_too_long` when the destination or its spare cannot exist; 502 `other_server` for a destination on another host; 403 `destination_refused` for the root, the same path, a path inside the other, or a name that differs only in case; 404 `not_found`; 409 `upload_running` when a running or paused upload or job holds the destination (including another spelling a card may take for the same name, or inside a folder), or when the source touches a held upload or active part file; 409 `parent_missing`; 412 `destination_exists` with `Overwrite: F`; 507 `storage_full`; and the refusals of copies below for the source and of changes below for the destination. |
| `PROPFIND /{path}` | `Depth: 0` or `1` | Lists properties of a path and, for `1`, its children. | 207, `application/xml`, a multi-status body | 400 `invalid_depth` for another depth; 403 `infinite_depth` with an XML body for `Depth: infinity` or none; 404 `not_found`. |
| `PROPPATCH /{path}` | An XML body, at most 16 KiB | Accepts every property and stores none. | 207, each property echoed with 200 | 413 `property_too_large`; 404 `not_found`; and the refusals of changes below. |
| `LOCK /{path}` | An XML body, optional; `Depth` | Grants a lock and holds none. | 201 for a new path, 200 for an existing one, with `Lock-Token` | 409 `parent_missing`; and the refusals of changes below. |
| `UNLOCK /{path}` | `Lock-Token` header | Always succeeds. | 204 | Nothing of its own. |

Where the server differs from the standard:

- A file listing is JSON for `GET` of a folder. `PROPFIND` gives the XML.
- `PROPFIND` takes only `Depth: 0` and `1`, answers every request as if it asked for all properties and ignores its body: `displayname`, `resourcetype`, `getcontentlength`, `getcontenttype`, `getlastmodified` and `getetag`, plus `quota-available-bytes` and `quota-used-bytes` for the root and `supportedlock` for the asked path. The tag is `"{size in hex}-{mtime in hex}"`. Folders have no tag or length.
- Locks are advisory. `LOCK` grants every lock for 3600 seconds and holds nothing, so two clients can lock the same path; `UNLOCK` ignores its token. A `LOCK` of a path that does not exist creates an empty file there, as most clients expect, and answers 201.
- `PROPPATCH` stores nothing; it answers each property as set.
- `GET` answers with `Content-Type` by the file's extension, `ETag`, `Last-Modified`, `Accept-Ranges: bytes` and `Cache-Control: no-cache`. It takes one byte range, `bytes=a-b`, `bytes=a-` or `bytes=-n`. A request with several ranges or another unit gets the whole file. `If-Range` keeps the range only while its tag or date still matches. Files named `.html`, `.htm`, `.svg` and `.xml` are sent with a sandbox policy so a browser runs no script in them.
- `COPY` and `MOVE` need a `Destination`; an absolute URL there must name the `Host` of the request, else 502 `other_server`. They replace a destination that exists, moving the old one to the undo space, unless `Overwrite: F`. When a case-only rename (`MOVE` or an undo restore) uses a bounded digest stepping stone (`~<32 hex>.kgb-rename`), the console logs `RENAME {path} by way of {spare}` (`respell_via`) before the first rename. Keep both on a clash cuts long names on a whole character to at most 255 UTF-16 units before adding `" (N)"` while keeping extensions (or cuts the whole name with the number last when the extension leaves no room).
- A `PUT` of a path with a name that starts with `._` or is `.DS_Store`, a Mac's metadata, answers 201 and stores nothing; a `LOCK` of such a missing name answers 201 and creates nothing. Neither is listed as a job.
- A `DELETE` or a `PUT` that replaces something answers with `X-Undo`, the id to pass to `POST /:api/undo/restore`.
- A `PUT` with `Content-Range` is a resumable upload. Every part but the last answers 202 `{"received":n}` with `X-KGB-Upload`; the next starts at `n`. The bytes wait in a hidden part file (held for two minutes of silence, protected from direct `PUT`, `DELETE`, `MOVE` and `COPY`) until the last one arrives, and `GET /:api/part` and `POST /:api/part` report them. A client may send one `X-KGB-Upload` token (1 to 64 ASCII letters, digits, `.`, `_` or `-`; duplicates answer 400 `invalid_header`), as the web page does; the server then requires that exact token on every later range, probe, delete and restart from byte 0 on the exact path (running or paused). Without `X-KGB-Upload`, the server issues a token in the `X-KGB-Upload` header of 202, `GET /:api/part` and `POST /:api/part`; the same address may still continue from `n > 0`, ask or drop with `DELETE /:api/part` without the header on the exact path (send `X-KGB-Upload` to isolate clients sharing one address), while any new upload from byte 0 (or any other spelling, token or address) answers 409 `upload_in_progress` until it sends the matching `X-KGB-Upload`, drops the held part with an authorized `DELETE /:api/part`, cancels the job with `POST /:api/cancel`, or the two-minute hold expires. A continuation whose `total` or offset does not match, or that has no matching in-memory held upload (such as after a restart), answers 416 `resume_mismatch`, and `GET /:api/part` and `POST /:api/part` report `{"received":0}` so uploads restart cleanly from byte 0.
- A `POST` to a file path signs in when it carries the PIN form, and answers 405 otherwise; every other method the table does not list answers 405 with `Allow`.

### Refusals of changes

While the console's own system keyboard is open, the console may sleep at any moment and cut a write short. Until it closes, every request that writes answers 503 `keyboard_open`: `PUT`, `DELETE`, `MKCOL`, `MOVE`, `COPY` and `LOCK` of a path, `POST /:api/install`, `PUT /:api/install/{name}`, `POST /:api/extract`, `POST /:api/backup`, `POST /:api/undo/restore`, `POST /:api/undo/forget`, `DELETE /:api/titles/{id}`, `PUT /:api/debug/null` and `POST /:api/debug/card`. The answer carries `Retry-After: 15`: nothing was changed, and the same request works once the keyboard has closed; a paused upload keeps what it holds for its two minutes. `GET` and `POST` of `/:api/part` and `/:api/install/{name}` still answer, with `"keyboard_open":true`: ask there before sending a large body, and each `POST` keeps a paused upload for two more minutes. While a request that writes runs, and for three seconds after the last one, the system keyboard does not open, so a folder copied by a WebDAV client is not refused in the middle. The console's Log names only the first refusal each time the keyboard is open.

`PUT`, `DELETE`, `MKCOL`, `MOVE`, `PROPPATCH` and `LOCK` are refused before they run, and `MOVE` and `COPY` refuse their destination too, and so do `POST /:api/install` with `delete=1`, `GET /:api/part`, `POST /:api/part`, `DELETE /:api/part` and the new folder of `POST /:api/extract`:

| Where | Answer |
|---|---|
| Inside `/!ctrnand` or `/!twlnand` | 403 `nand_read_only`, or 404 `not_found` while NAND is not open. |
| Inside `/!card` | 403 `game_card_read_only`. |
| Inside `/!saves` | 403 `saves_read_only`. |
| The app's own state files in `/3ds/kgb/` (`settings.ini`, `resume`, `net-v1`, `homebrew.tsv`, `homebrew.sha256`, `homebrew.sha256.sig`, `homebrew.icons`, `games.tsv`, `games.sha256`, `games.sha256.sig`, `games.index`, `play-later.tsv`, `homebrew.checked`, `games.checked`, `kgb.checked`, `titles-v1`, `done-v1`, `autorun-v1`, `removed-v1`, `codes-checked-v1`, `plays-v1`, `asides-v1`, `parts-v1`, `music-v1`, `dirs-v1`, `playlists-v1`, `music-resume-v1`, `store-v1`, `stores-v1`, `views-v1`, `last-links`, `panics-v1`), what a save leaves of them, what did not read and has `.bad` after its name, the folders `stores` and `update` beside them with all they hold, and every folder above them, `/` included | 403 `kept_read_only`. |
| The undo space, `/3ds/kgb/undo` | 403 `undo_private` for the folder itself. Inside it, a path answers as a missing one does, 404 `not_found` or 409 `parent_missing`; the space does not show in listings. |

`COPY`, `POST /:api/extract`, and `POST /:api/install` with a `path` and no `delete=1`, refuse their source: anything in NAND with 403 `nand_read_only`, or 403 `unique_to_console` for the files that identify the console; the state files and what holds them with 403 `kept_read_only`; and `settings.ini`, which holds the app password, and every folder that holds it, the root included, with 403 `settings_unreadable`. A copy out of `/!card` or `/!saves` is allowed. A `COPY` out of the undo space answers 404 `not_found`; `POST /:api/install` with a `path` in it answers 403 `undo_private`, with `delete=1` or without, and so does `POST /:api/extract`.

Reading is refused less: a `GET` of `settings.ini` answers 403 `settings_unreadable`, and a `GET` of a file in NAND that identifies the console answers 403 `unique_to_console`; `ls` and `tree` mark those files `unreadable`. The other state files can be read.

Deleting the root answers `kept_read_only`, because the root holds the state files; the code `root_protected` is defined and no route answers it in this release.

Examples:

```
PUT /notes.txt, a new file  -> 201
PUT /notes.txt, replacing   -> 204, X-Undo: 1
DELETE /notes.txt           -> 204, X-Undo: 1
PUT /!saves/x               -> 403, text: save data changes only by a restore, restore a backup in Titles on the console
PUT /3ds/kgb/settings.ini   -> 403, text: settings change on the console, do it on the console
MKCOL /roms (twice)         -> 405, text: already exists, choose another name
GET /missing.txt            -> 404, text: Not found, check the path (No such file or directory (os error 2))
GET /big.bin, Range: bytes=2-4 -> 206, Content-Range: bytes 2-4/10
GET /notes.txt, If-None-Match: "b-6b2471b8" -> 304
PUT /big.bin, Content-Range: bytes 0-4/10 -> 202, {"received":5}
```

## Errors

Every failure has a `code` and a status. `error` is the English text of the default language. Many codes come from deep in the console, such as the title and package codes, and show on several routes; a route's table names the ones it checks itself. The two rows with status 499, `paused` and `connection_closed`, stand for a connection that is gone, so no client reads them as an HTTP status. `collection_read_only` is used by the web page's own checks and no route answers it. `time_unsynchronized`, `time_refused`, `time_wrong` and `no_time_reply` come only from the console's clock check, which an API answer shows at most in a `log` line. `undo_needed`, `ticket_copies_full`, `no_sd_titles`, `tickets_taken_along`, `ticket_not_deleted` and `copy_differs` come only from the console's removal of unused tickets and mods, which an API answer shows at most in a `recent` row or a `log` line. `song_damaged`, `song_unsupported`, `sound_firmware_missing` and `playlists_newer` come only from the console's Music tab, which an API answer shows at most in a `log` line. `core_missing`, `core_path_too_long` and `core_path_unreadable` come only from launching an older system's game on the console, which an API answer shows at most in a `log` line.

| Code | Status | English `error` text |
|---|---|---|
| `not_found` | 404 | Not found |
| `invalid_path` | 400 | Invalid path |
| `not_on_card` | 400 | Not on the SD card |
| `path_too_long` | 400 | Path too long |
| `missing_path` | 400 | Missing path |
| `invalid_content_range` | 400 | Invalid content range |
| `invalid_request_line` | 400 | Invalid request line |
| `invalid_header` | 400 | Invalid header |
| `duplicate_framing` | 400 | Duplicate header |
| `invalid_length` | 400 | Invalid length |
| `invalid_framing` | 400 | Invalid framing |
| `invalid_request` | 400 | Invalid request |
| `invalid_data` | 400 | Unexpected data |
| `invalid_transfer_id` | 400 | Invalid transfer id |
| `invalid_undo_id` | 400 | Invalid undo id |
| `invalid_sequence` | 400 | Invalid sequence |
| `invalid_media` | 400 | Invalid media |
| `invalid_title_id` | 400 | Invalid title id |
| `not_launchable` | 400 | Not a launchable title |
| `invalid_depth` | 400 | Invalid depth |
| `unknown_algorithm` | 400 | Unknown algorithm |
| `missing_destination` | 400 | Missing destination |
| `invalid_destination` | 400 | Invalid destination |
| `invalid_size` | 400 | Invalid size |
| `missing_install_name` | 400 | Missing install name |
| `missing_link` | 400 | Missing link |
| `link_invalid` | 400 | Unreadable link |
| `link_credentials` | 400 | Links with a user name or password are not supported |
| `link_unsupported` | 400 | Link is not http or https |
| `link_too_long` | 400 | Link too long |
| `link_to_console` | 400 | Link points to this console |
| `link_not_encrypted` | 400 | Address not encrypted |
| `too_many_links` | 400 | Too many links |
| `links_waiting` | 409 | Too many links waiting |
| `installs_waiting` | 409 | Too many installs waiting |
| `missing_file_stem` | 400 | Missing file stem |
| `into_itself` | 400 | Into itself |
| `unauthorized` | 401 | Authentication required |
| `pin_expired` | 401 | PIN expired |
| `nand_pin_needed` | 401 | NAND PIN needed |
| `collection_read_only` | 403 | Collection is not writable |
| `system_not_installed` | 403 | System titles are not installed |
| `system_not_removed` | 403 | System titles are not removed |
| `root_protected` | 403 | Cannot delete root |
| `nand_read_only` | 403 | NAND is read-only |
| `game_card_read_only` | 403 | The game card is read-only |
| `saves_read_only` | 403 | Save data changes only by a restore |
| `kept_read_only` | 403 | Settings change on the console |
| `undo_private` | 403 | Kept for undo only |
| `undo_holds_tickets` | 403 | Holds copies of deleted tickets |
| `undo_gone` | 404 | No longer in the undo space |
| `settings_unreadable` | 403 | settings.ini holds the app password |
| `unique_to_console` | 403 | Unique to this console |
| `destination_refused` | 403 | Invalid destination |
| `infinite_depth` | 403 | Infinite depth unsupported |
| `access_denied` | 403 | Access denied |
| `nand_off` | 403 | NAND access off |
| `nand_unconfirmed` | 403 | NAND change not confirmed |
| `cross_site` | 403 | Request from another site |
| `unsigned_release` | 403 | KGB package not signed |
| `release_signature_wrong` | 403 | Release signature wrong |
| `unknown_title` | 404 | Unknown title |
| `not_in_games_table` | 404 | The title is not in the games table |
| `game_card_missing` | 404 | No game card inserted |
| `card_unreadable` | 500 | Apps cannot read this card's game data |
| `launcher_missing` | 404 | No Homebrew Launcher title installed |
| `twilight_missing` | 404 | No TWiLight Menu++ title installed |
| `twilight_files_missing` | 404 | Missing TWiLight Menu++ files |
| `bootstrap_missing` | 404 | Missing or incomplete nds-bootstrap |
| `game_path_unwritable` | 400 | Folder names TWiLight Menu++ cannot read |
| `ticket_db_unreadable` | 500 | Ticket database unreadable |
| `ticket_unreadable` | 500 | Ticket unreadable |
| `undo_needed` | 409 | The undo space is off or too small |
| `ticket_copies_full` | 409 | The undo space holds 2,000 ticket copies |
| `play_later_installed` | 409 | Installed titles are not added to Play later |
| `play_later_full` | 409 | Play later is full |
| `no_sd_titles` | 409 | The SD card lists no titles |
| `tickets_taken_along` | 500 | The console deleted more tickets than asked |
| `ticket_not_deleted` | 500 | The ticket is still on the console |
| `ticket_not_installed` | 500 | The ticket is not on the console after installing |
| `copy_differs` | 500 | The kept copy reads back different |
| `ticket_differs` | 409 | A different ticket with this ID is on the console |
| `unknown_endpoint` | 404 | Unknown endpoint |
| `web_disabled` | 404 | Web page disabled |
| `method_not_allowed` | 405 | Method not allowed |
| `collection_exists` | 405 | Already exists |
| `request_timeout` | 408 | Request timed out |
| `destination_is_folder` | 409 | Destination is a directory |
| `upload_in_progress` | 409 | Upload already in progress |
| `upload_running` | 409 | Upload still running |
| `parent_missing` | 409 | Parent missing |
| `not_a_folder` | 409 | Not a directory |
| `not_a_file` | 409 | Not a file |
| `upload_interrupted` | 409 | Upload interrupted |
| `interrupted` | 409 | App closed before it ended |
| `running_app_replace` | 409 | Cannot replace the running app |
| `same_version` | 409 | This version is already installed |
| `release_not_newer` | 409 | Not newer than this KGB |
| `running_app_delete` | 409 | Cannot delete the running app |
| `release_mismatch` | 409 | Package is not the signed release |
| `battery_critical` | 409 | Battery critical, connect the charger |
| `needs_new_console` | 409 | Requires a New 3DS |
| `exists` | 409 | Exists already |
| `already_in_place` | 409 | Already in place |
| `already_running` | 409 | Already running |
| `already_closing` | 409 | Already closing |
| `transfers_running` | 409 | Transfers are running |
| `unsaved_text` | 409 | The console holds unsaved text |
| `sweep_running` | 409 | Unused tickets are being removed |
| `no_activity` | 409 | No job running |
| `list_older` | 409 | Table older than the last one |
| `not_adjustable` | 409 | Not adjustable here |
| `cancelled` | 409 | Cancelled |
| `console_only` | 409 | Only the console can press now |
| `remote_not_watching` | 409 | This page does not watch the screens |
| `touch_held` | 409 | Another page holds the touch screen |
| `destination_exists` | 412 | Destination exists |
| `file_changed` | 412 | File changed since it was read |
| `too_large` | 413 | File too large |
| `exefs_too_large` | 413 | ExeFS file over the 16 MiB limit |
| `fat_limit` | 413 | File exceeds FAT limit |
| `cia_too_large` | 413 | CIA over the 4 GiB file limit |
| `spool_fat_limit` | 413 | Spool exceeds FAT limit |
| `property_too_large` | 413 | Property document too large |
| `archive_too_large` | 413 | Archive directory too large |
| `invalid_cia_header` | 415 | Invalid CIA header |
| `invalid_package_size` | 415 | Invalid package size |
| `package_header_large` | 415 | Package header exceeds 64 KiB |
| `missing_package_title` | 415 | Missing package title |
| `unsupported_package` | 415 | Unsupported package |
| `image_encrypted` | 415 | Encrypted cartridge image |
| `image_damaged` | 415 | Cartridge image damaged or incomplete |
| `not_an_archive` | 415 | Not an archive |
| `not_a_program` | 415 | Not a 3DSX program |
| `archive_encrypted` | 415 | Encrypted archive |
| `archive_multi_part` | 415 | Multi-part archive |
| `archive_unsupported` | 415 | Unsupported compression |
| `archive_damaged` | 415 | Damaged archive |
| `backup_damaged` | 415 | Damaged archive |
| `archive_checksum` | 415 | Archive checksum mismatch |
| `archive_name_refused` | 415 | Name in the archive not allowed |
| `install_needs_file` | 415 | Install source must be a file |
| `collection_body` | 415 | Collection body unsupported |
| `resume_mismatch` | 416 | Resume offset mismatch |
| `range_not_satisfiable` | 416 | Range past the end |
| `bad_expectation` | 417 | Unsupported expectation |
| `wrong_host` | 421 | Not this console's address |
| `other_server` | 502 | Destination on another server |
| `invalid_reply` | 502 | Unreadable reply |
| `secure_failed` | 502 | Secure connection failed |
| `site_answered` | 502 | {} answered an error ({}) |
| `site_missing` | 502 | {} answered an error ({}) |
| `too_many_redirects` | 502 | Too many redirects |
| `insecure_redirect` | 502 | Redirect away from HTTPS |
| `old_security` | 502 | Site only offers older security |
| `not_encrypted` | 502 | Address not encrypted |
| `unknown_authority` | 502 | Unknown certificate authority |
| `certificate_wrong_name` | 502 | Certificate names another site |
| `certificate_expired` | 502 | Certificate expired |
| `certificate_unsupported` | 502 | Certificate not supported |
| `certificate_signature_wrong` | 502 | Certificate signature wrong |
| `no_certificate` | 502 | No certificate from the site |
| `certificate_changed` | 502 | Certificate changed |
| `connect_failed` | 502 | Connection failed |
| `host_not_found` | 502 | Host not found |
| `dns_refused` | 502 | DNS server refused |
| `time_unsynchronized` | 502 | Time server not synchronized |
| `time_refused` | 502 | Time server refused |
| `time_wrong` | 502 | Time server gave a wrong date |
| `reply_too_large` | 502 | Reply too large |
| `published_unreadable` | 502 | Published file unreadable |
| `published_unsigned` | 502 | Published file unsigned |
| `published_signature_wrong` | 502 | Published signature wrong |
| `hash_mismatch` | 502 | Table hash mismatch |
| `head_too_large` | 431 | Request head too large |
| `line_too_long` | 431 | Line too long |
| `too_many_tries` | 429 | Too many wrong PINs |
| `failed` | 500 | Operation failed |
| `helper_stopped` | 500 | Transfer helper stopped |
| `camera_failed` | 500 | Camera stopped working |
| `camera_frames` | 500 | Camera keeps dropping pictures |
| `certificates_missing` | 500 | Console certificates not found |
| `closing` | 503 | Console is closing |
| `app_in_background` | 503 | An install cannot begin while KGB is behind the HOME Menu |
| `keyboard_open` | 503 | Nothing is written while the system keyboard is open on the console |
| `no_wifi` | 503 | No Wi-Fi |
| `no_dns_server` | 503 | No DNS server |
| `no_thread` | 503 | No thread free |
| `loader_missing` | 503 | Homebrew loader not answering |
| `titles_unread` | 503 | Title list still being read |
| `remote_busy` | 503 | Two pages watch the screens already |
| `presses_waiting` | 503 | The console has not taken the last presses |
| `port_unavailable` | 503 | Server port unavailable |
| `random_unavailable` | 503 | No random numbers from the console |
| `camera_unavailable` | 503 | Camera unavailable |
| `camera_busy` | 503 | Camera in use |
| `no_dns_reply` | 504 | No DNS reply |
| `no_time_reply` | 504 | No reply from the time server |
| `list_stale` | 504 | List may be out of date |
| `sd_full` | 507 | Insufficient SD space |
| `spool_full` | 507 | Insufficient spool space |
| `nand_full` | 507 | Insufficient NAND space |
| `storage_full` | 507 | Not enough space |
| `paused` | 499 | Upload paused |
| `connection_closed` | 499 | Connection closed early |
| `song_damaged` | 400 | Damaged song |
| `song_unsupported` | 415 | Song format not supported |
| `sound_firmware_missing` | 404 | No sound firmware in the HOME Menu |
| `playlists_newer` | 409 | Playlists made by a later version |
| `playlists_full` | 409 | No room for another playlist |
| `playlist_full` | 409 | The playlist is full |
| `core_missing` | 404 | No RetroArch core title installed |
| `core_path_too_long` | 400 | Path too long for RetroArch |
| `core_path_unreadable` | 400 | Path RetroArch cannot open |
| `save_backup_failed` | 500 | Save data could not be backed up |
| `save_not_restored` | 500 | Save data not restored, backup kept |
| `save_size_changed` | 409 | Save size changed, backup kept |
| `save_missing` | 409 | New title has no save, backup kept |
| `save_unreadable` | 500 | Save unreadable |
| `details_mismatch` | 502 | App details do not match the table |
| `script_step` | 415 | Install step not supported |
| `script_path` | 403 | Install path not allowed |
| `script_unsigned` | 403 | Start-up or system file, for the signed store only |
| `script_pattern` | 415 | File name pattern not supported |
| `script_looks` | 415 | File name search takes too long |
| `script_files` | 413 | More files than one install may bring |
| `script_bytes` | 413 | Larger than one install may be |
| `script_rar` | 415 | A RAR archive, which install scripts may not use |
| `release_file_missing` | 502 | No matching file in the release |
| `release_limit` | 502 | GitHub takes no more requests this hour |
| `nothing_extracted` | 502 | Nothing to install in the archive |
| `not_a_store` | 415 | Not a store file |
| `store_version` | 415 | Store format not supported |
| `store_too_many_apps` | 413 | Too many apps in the store |
| `store_listed` | 409 | Store already added |
| `store_covered` | 409 | Its apps are under Homebrew already |
| `stores_full` | 409 | No room for another store |

## What is not promised

The API changes with the releases, and `CHANGES.md` is where each release's changes are named. This release marks no route as internal: the code treats every route above alike. The routes the web page uses for itself, the screen mirror above all, and the debug routes, which exist to measure and tune the console, are the likeliest to change; the text of `error` and `fix` follows the console's language and wording. A script that depends on a route should read `CHANGES.md` when it updates the app.
