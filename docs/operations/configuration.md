# Configuration

Reference for `satwebreceiver.json`, option by option. Module: [swr-config](../modules/swr-config.md).
Requirements: [configuration.md](../requirements/configuration.md).

Without the file the defaults apply and the fact is logged; the first save creates it. Every save is
atomic and keeps a previous good copy, and an invalid file found at startup is preserved and replaced
instead of stopping the station: [recovery.md](recovery.md). The Configuration page of the web interface
edits the same file with typed controls, never with code
([ADR-018](../architecture/decisions/ADR-018-no-code-in-the-interface.md)). Never put passwords, tokens or other secrets in this file.

## Location

In order: `--config <path>`, the variable `SATWEBRECEIVER_CONFIG`, or `satwebreceiver.json` inside the
data directory. The data directory used to place the file is `--data-dir`, the variable
`SATWEBRECEIVER_DATA_DIR`, or `data` under the working directory. Maximum file size: 1 MiB. The file
must be UTF-8 JSON (a byte order mark is accepted).

## Document

A top-level `schemaVersion` (integer, current version **2**) and 15 sections, one object each, with
`camelCase` keys. Every option has a default: a missing file, a missing section or a missing key
yields it. The complete default document, as the application writes it:

```json
{
  "schemaVersion": 2,
  "general": { "dataDir": "data", "logLevel": "information" },
  "network": { "listenAddress": "0.0.0.0", "port": 8790, "allowedHosts": [] },
  "interface": {}, "security": { "sessionIdleMinutes": 480, "sessionLifetimeDays": 7 },
  "sdr": { "scanIntervalSeconds": 3, "simulatedDevicesEnabled": false,
    "maxConnectedDevices": 1, "devices": {} },
  "satellites": {}, "antenna": {}, "pipelines": {},
  "processing": {}, "storage": { "productsDir": "products", "minFreeMib": 512, "keepOnlyImages": true, "retentionPolicies": { "composite-usrg-geocolor": "...", "...": "four policies, task 431" }, "retentionIntervalMinutes": 60, "backupIntervalHours": 24, "backupKeep": 7, "bulletinBudgetMib": 256, "bulletinAlertGraceDays": 3, "bulletinFollowDays": 30, "bulletinMaxEventDays": 14, "bulletinFollow": "", "bulletinDropClasses": "other", "textIndexEnabled": true, "textIndexFlushSeconds": 60, "textIndexFlushBatch": 500, "textIndexBufferRecords": 2000, "textIndexBufferMib": 16, "textIndexBulletinDays": 30, "textIndexDcsDays": 30, "textIndexMaxMib": 1024, "textIndexDcsAllPlatforms": true, "textIndexDcsFilterFile": "" }, "images": { "thumbnailSize": 256, "previewMaxSide": 2048, "tileSize": 512, "jpegQuality": 85, "tilesKeepDays": 7, "animationMaxFrames": 96, "animationFfmpegPath": "", "animationMaxExportMib": 200 }, "monitoring": {},
  "alerts": {},
  "plugins": { "goesHritStoreLritFiles": true }
}
```

A section that is present must be an object. Unknown keys, inside a section or at the top level, are
**errors**: a mistyped key is reported instead of silently falling back to a default. See
[Validation](#validation).

## Sections

| Section | Purpose | Options in this version |
|---|---|---|
| `general` | Data directory, logging and the recovery after an unexpected shutdown | `dataDir`, `logLevel`, `resumeAfterUnexpectedShutdown`, `crashLoopLimit`, `crashLoopWindowMinutes` |
| `network` | Listening address, port, accepted host names, HTTPS, trusted reverse proxies | `listenAddress`, `port`, `allowedHosts`, `https`, `certificateFile`, `privateKeyFile`, `httpRedirectPort`, `trustedProxies` |
| `interface` | Web interface defaults | `language` |
| `security` | Authentication and sessions (never secrets) | `sessionIdleMinutes`, `sessionLifetimeDays` |
| `sdr` | Receivers and their parameters | `scanIntervalSeconds`, `simulatedDevicesEnabled`, `maxConnectedDevices`, `devices`, `playbackFiles` |
| `satellites` | Satellite selection and frequency corrections | `selection`, `frequencyOverrides` |
| `antenna` | Station and antenna alignment | none yet |
| `pipelines` | Reception pipeline instances | `instances` |
| `processing` | Decoding and image processing; performance profile overrides | `profileOverrides` |
| `storage` | Where products are written, the free space they must keep, which kinds are stored, the retention policies and the weather bulletin retention | `productsDir`, `minFreeMib`, `keepOnlyImages`, `keepOriginalImageFiles`, `keepEmwinText`, `keepEmwinGraphics`, `keepTextMessages`, `keepDcsFiles`, `keepOtherFiles`, `retentionPolicies`, `retentionIntervalMinutes`, `backupIntervalHours`, `backupKeep`, `bulletinBudgetMib`, `bulletinAlertGraceDays`, `bulletinFollowDays`, `bulletinMaxEventDays`, `bulletinFollow`, `bulletinDropClasses`, `textIndexEnabled`, `textIndexFlushSeconds`, `textIndexFlushBatch`, `textIndexBufferRecords`, `textIndexBufferMib`, `textIndexBulletinDays`, `textIndexDcsDays`, `textIndexMaxMib`, `textIndexDcsAllPlatforms`, `textIndexDcsFilterFile` |
| `database` | Database engine of the metadata and histories, and how to reach it ([ADR-024](../architecture/decisions/ADR-024-database-backends.md)) | `backend`, `sqliteFile`, `host`, `port`, `name`, `user`, `tlsMode`, `caFile`, `connectTimeoutSeconds` |
| `images` | Image products | none yet |
| `monitoring` | System monitor, the reception quality history and the metrics history | `qualityHistory`, `metricsHistory` |
| `alerts` | Alert rules, noise settings and delivery channels | `rules`, `noise`, `channels` |
| `plugins` | Plugin settings | `goesHritStoreLritFiles` |

A section without options is an empty object. Its options are added by the task that implements
their consumer, never ahead of the feature.

## Options

"Restart" means the option is read once at startup: a changed value is stored but takes effect only
after a restart, and the manager reports the restart as pending. "Reception" means a change can
interrupt or alter an ongoing reception. Both flags, the limits and the description key of every
option are also available to the program as field descriptors ([swr-config](../modules/swr-config.md#field-descriptors)).

| Key | Default | Environment variable | Accepted values | Restart | Reception |
|---|---|---|---|---|---|
| `general.dataDir` | `data` | `SATWEBRECEIVER_DATA_DIR` (and `--data-dir`) | Non-empty path of at most 4096 bytes. A relative value in the file is relative to the file's directory; elsewhere to the working directory | yes | no |
| `general.logLevel` | `information` | `SATWEBRECEIVER_GENERAL_LOG_LEVEL` | `error`, `warning`, `information`, `debug`, `trace` (any case) | yes | no |
| `general.resumeAfterUnexpectedShutdown` | `true` | none (only the file, or the Configuration page) | `true` or `false`: after an unexpected shutdown, resume the operating state of the previous run ([recovery](recovery.md#operating-state)) | yes | no |
| `general.crashLoopLimit` | `3` | none | Integer 1 to 20: above this number of unexpected shutdowns within the window, the operating state is not resumed | yes | no |
| `general.crashLoopWindowMinutes` | `30` | none | Integer 1 to 1440, minutes | yes | no |
| `network.listenAddress` | `0.0.0.0` | `SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS` | IPv4 or IPv6 address (not a host name). Any address is valid in the file and is always used ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md), [network-security.md](../security/network-security.md#listening-and-remote-access)) | yes | no |
| `network.port` | `8790` | `SATWEBRECEIVER_NETWORK_PORT` | Integer 1 to 65535 (a JSON number in the file) | yes | no |
| `network.allowedHosts` | none | `SATWEBRECEIVER_NETWORK_ALLOWED_HOSTS` | List of host names (letters, digits, hyphens and dots, at most 253 bytes each) accepted in the `Host` header besides `localhost` and the loopback addresses: a JSON array of texts in the file, comma-separated in the variable, at most 64 entries. Needed to reach the server by a name, for example `receiver.local`; behind a reverse proxy, the public name. Also names the generated HTTPS certificate covers (names and IPv4 addresses) | yes | no |
| `network.https` | `off` | none (only the file, or the Configuration page) | `off` (plain HTTP, the default), `files` (the certificate and key of `network.certificateFile` and `network.privateKeyFile`) or `generated` (the station creates and keeps its own certificate authority and server certificate in `<dataDir>/tls/`). HTTPS that is configured and cannot be served stops the start; there is no fallback to plain HTTP ([native HTTPS](../security/network-security.md#native-https)) | yes | no |
| `network.certificateFile` | empty | none | Absolute path (at most 4096 bytes, no `..`) of the certificate chain in PEM, the server certificate first. Required when `network.https` is `files`, ignored otherwise | yes | no |
| `network.privateKeyFile` | empty | none | Absolute path of the private key in PEM. Required when `network.https` is `files`, ignored otherwise. Never put the key in the configuration; keep the file readable by the station account only | yes | no |
| `network.httpRedirectPort` | `0` (off) | none | Integer 0 to 65535. A port on the listen address where plain HTTP requests are answered with a redirect to HTTPS (`307`, only for an allowed host). Needs `network.https` other than `off` and a port different from `network.port` | yes | no |
| `network.phoneHttpsPort` | `8791` | none | Integer 0 to 65535; `0` off. A second address by HTTPS, with the generated certificate, for a phone's compass ([network-security](../security/network-security.md#https-address-for-a-phone)). Opened only with `network.https` `off`, a listening address that is not loopback and a port other than `network.port` | yes | no |
| `network.trustedProxies` | none | none | List (at most 64) of addresses or networks in CIDR notation of the reverse proxies whose forwarding headers are believed: `127.0.0.1`, `::1`, `10.0.0.0/24`. `0.0.0.0/0` and `::/0` are refused. Empty means no proxy is trusted and every forwarding header is ignored ([reverse proxy](../security/network-security.md#reverse-proxy)) | yes | no |
| `security.sessionIdleMinutes` | `480` | none (only the file, or the Configuration page) | Integer 15 to 1440 (minutes): a session not used for this long ends ([authentication.md](../security/authentication.md#sessions)). A value outside is rejected, so expiry cannot be turned off | yes | no |
| `security.sessionLifetimeDays` | `7` | none (only the file, or the Configuration page) | Integer 1 to 30 (days): a session ends this long after sign-in, used or not | yes | no |
| `security.wsMaxConnections` | `0` | none (only the file, or the Configuration page) | Integer 0 to 64: simultaneous real-time (WebSocket) connections; `0` uses the performance profile (16, 8 on a Raspberry Pi 3) ([websocket-security.md](../security/websocket-security.md#limits)) | yes | no |
| `security.wsMaxConnectionsPerUser` | `8` | none (only the file, or the Configuration page) | Integer 1 to 64: simultaneous WebSocket connections of one signed-in user | yes | no |
| `security.wsMaxConnectionsPerAddress` | `8` | none (only the file, or the Configuration page) | Integer 1 to 64: simultaneous WebSocket connections from one client address (the one a trusted proxy reports, or the peer) | yes | no |
| `security.rateLimitEnabled` | `true` | none (only the file, or the Configuration page) | `true` or `false`: the request rate limiter. `false` is refused unless `network.listenAddress` is a loopback address; sign-in throttling stays on regardless ([rate-limiting.md](../security/rate-limiting.md)) | yes | no |
| `security.rateLimitReadPerMinute` | `0` | none (only the file, or the Configuration page) | Integer 0 or 600 to 12000: read requests (and files of the interface) per minute of one client address or user; `0` uses the performance profile (1800, 1200 on a Raspberry Pi 3) | yes | no |
| `security.rateLimitWritePerMinute` | `0` | none (only the file, or the Configuration page) | Integer 0 or 60 to 3000: requests that change something per minute of one client; `0` uses the profile (300, 180 on a Raspberry Pi 3) | yes | no |
| `security.rateLimitHeavyPerMinute` | `0` | none (only the file, or the Configuration page) | Integer 0 or 6 to 600: heavy operations (downloads, exports, re-index, retention preview and run, log export) per minute of one client; `0` uses the profile (30, 12 on a Raspberry Pi 3) | yes | no |
| `security.rateLimitBurstSeconds` | `20` | none (only the file, or the Configuration page) | Integer 5 to 60: how many seconds of its rate a client may send at once, for every class | yes | no |
| `security.httpHeaderReadTimeoutSeconds` | `10` | none (only the file, or the Configuration page) | Integer 2 to 60: seconds a client has to send the request line and headers (and the next request on an open connection) before the connection is closed ([network-security.md](../security/network-security.md#connection-limits)) | yes | no |
| `security.httpMaxConnections` | `512` | none (only the file, or the Configuration page) | Integer 16 to 4096: simultaneous HTTP connections of each listener; one beyond it is closed | yes | no |
| `interface.language` | `en` | none (only the file, or the Configuration page) | `en` or `pt-BR` (any case). The language of the web interface, kept on the server so every browser that opens the station shows it; applies at once when saved from the interface | no | no |
| `interface.dashboardStyle` | `widgets-story` | none (only the file, or the Configuration page) | `widgets-story`, `clean-analytics`, `mission-control` or `signal-chain`. The dashboard style of a user who made no choice of their own ([ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md)); applies at once | no | no |
| `interface.dashboardPreset` | `owner` | none (only the file, or the Configuration page) | `owner`, `operator` or `minimal`: the default layout of a dashboard style for a user who never edited it; applies at once | no | no |
| `interface.theme` | `light` | none (only the file, or the Configuration page) | `light`, `dark` or `system` (the colour scheme of the device). The theme of a user who made no choice, and of the sign-in screen; applies at once | no | no |
| `interface.density` | `style` | none (only the file, or the Configuration page) | `style` (the density of the dashboard style), `comfortable` or `compact`; applies at once | no | no |
| `interface.menuVariant` | `story` | none (only the file, or the Configuration page) | `story`, `analytics`, `mission`, `signal` or `classic` (the menu as it was before ADR-044); applies at once | no | no |
| `sdr.scanIntervalSeconds` | `3` | none (only the file, or the Configuration page) | Integer 1 to 60 (seconds, a JSON number): how often the device manager searches the receivers for plugged and removed devices | yes | no |
| `sdr.simulatedDevicesEnabled` | `false` | none (only the file, or the Configuration page) | `true` or `false` (a JSON boolean). Lists the units of the simulated driver (demonstration and tests), always flagged as simulated | yes | no |
| `sdr.maxConnectedDevices` | `1` | none (only the file, or the Configuration page) | Integer 1 to 8: how many receivers the device manager may have connected at the same time; a further Connect is refused | yes | no |
| `pipelines.instances` | `{}` (no instance) | none (the file, or the reception editor of the Configuration page: no JSON typed, [guide](../user-guide/creating-a-reception.md)) | Object `{ "<name>": { "plugin", "pipeline", "source", "satellite", "parameters", "autostart" } }`, at most 32: see [Pipeline instances](#pipeline-instances). Applied when saved (task 232); a running instance is marked *restart needed* | no | yes |
| `storage.productsDir` | `products` | none (only the file, or the Configuration page) | Path of at most 4096 bytes, no `..` or `.` component: **absolute**, or **relative to the data directory** (a relative value stays inside it). Refused: the file system root, the directory of the executable, a system directory (`/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/proc`, `/sbin`, `/sys`, `/usr`, `C:\Windows`, `C:\Program Files`) and, on Windows, a rooted or drive-relative path such as `\x` or `C:x`. Where received products are written (`<dir>/<satellite>/<YYYY>/<MM>/<DD>/<type>/`, [storage.md](storage.md)); the temporary area and the other areas stay in the data directory. Read when a pipeline instance starts and applied when no other reception is running: saved while receptions run, it applies when they have all stopped and the next one starts. Products already written are **not moved**: they stay in the previous folder. The storage monitor follows the folder in force at startup | no | no |
| `storage.keepOnlyImages` | `true` | none (only the file, or the Configuration page: the *Keep only images* switch of Storage) | `true` or `false`. On: only the satellite images (`image-abi`, `image-nws`, `image-other`) and what the image tasks make from them are stored; every other kind (EMWIN text and graphics, text messages and their renditions, DCS, other files, the original LRIT files of the images) is **dropped as it arrives and never written** ([what is dropped and where](../modules/swr-plugin-goes-hrit.md#images-only-reception)); the one exception is the text for the search database: with `storage.textIndexEnabled` on (the default) the EMWIN text and the DCS files are still decoded and their text is recorded in the search database, while their raw files are dropped ([task 386](../modules/swr-plugin-goes-hrit.md#text-decoded-for-the-search-database)). It wins over every `storage.keep*` choice below and over `plugins.goesHritStoreLritFiles`. **Change of default (task 255):** a file without the option means `true`, so a station upgraded from an earlier version stops storing the other kinds at its next pipeline start; nothing already stored is deleted or hidden (retention: [retention.md](retention.md)). Read when a pipeline instance starts | no | no |
| `storage.keepOriginalImageFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds of the Configuration page, Advanced mode) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the original LRIT files of the images (`lrit-image`). When the file does not give it, it takes `plugins.goesHritStoreLritFiles` (compatibility alias). Read when a pipeline instance starts | no | no |
| `storage.keepEmwinText` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the EMWIN text products (`emwin-text`). Read when a pipeline instance starts | no | no |
| `storage.keepEmwinGraphics` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the EMWIN graphics (`emwin-graphic`, weather charts, not satellite images). Read when a pipeline instance starts | no | no |
| `storage.keepTextMessages` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the text messages (`text-nws`, `text-gts`, `text-admin`) and their renditions (`text-rendition`). Read when a pipeline instance starts | no | no |
| `storage.keepDcsFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the DCS files (`unhandled-dcs`). When the file does not give it, it takes `plugins.goesHritStoreLritFiles`. Read when a pipeline instance starts | no | no |
| `storage.keepOtherFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the other files (`unhandled-other`, `emwin-unknown`: kinds the station does not decode). When the file does not give it, it takes `plugins.goesHritStoreLritFiles`. Read when a pipeline instance starts | no | no |
| `storage.retentionPolicies` | the four short-retention policies of the USRG composites (task 431, [retention.md](retention.md#short-retention-of-the-usrg-composites)); with the key, only what it says | none (only the file, or the retention panel of the Configuration page) | Object of at most 32 policies by identifier: selector sets (`satellites`, `productTypes`, `statuses`), one criterion (`maxAge` with a unit from minutes to weeks, `maxTotalMib`, `maxFiles`) and an optional `schedule` of its own (task 257; the shape with `satellite`, `productType` and `maxAgeDays` is still read); shape, rules and the enabling rule in [retention.md](retention.md#policies). Read at each evaluation | no | no |
| `storage.retentionIntervalMinutes` | `60` | none | Integer 5 to 10080 (minutes): the interval of the scheduled evaluation of the enabled policies that have no `schedule` of their own. Read before each wait | no | no |
| `storage.backupIntervalHours` | `24` | none | Integer 0 to 8760 (hours): how often the automatic backup runs ([backup.md](backup.md)); `0` turns it off. Read at each check | no | no |
| `storage.backupKeep` | `7` | none | Integer 1 to 100: automatic backups kept; the oldest beyond it are removed after each automatic backup | no | no |
| `storage.bulletinBudgetMib` | `256` | none | Integer 1 to 65536 (MiB): the total size of the stored weather bulletins (compressed text). When exceeded, the oldest followed bulletins go first, then expired alerts, and as a last resort the oldest latest-only bulletins; an alert that has not expired is never removed by the budget ([weather-bulletins.md](../protocols/weather-bulletins.md#retention-tiers)). Read at each cycle of the bulletin worker | no | no |
| `storage.bulletinAlertGraceDays` | `3` | none | Integer 0 to 90 (days): how long an alert bulletin is kept after its expiry. Read at each cycle | no | no |
| `storage.bulletinFollowDays` | `30` | none | Integer 1 to 365 (days): how long a followed bulletin is kept, counted from reception; applies to bulletins stored afterwards. Read at each cycle | no | no |
| `storage.bulletinMaxEventDays` | `14` | none | Integer 1 to 60 (days): the longest life of an alert event, whatever its VTEC end says. Read at each cycle | no | no |
| `storage.bulletinFollow` | `""` | none | Text of at most 5248 bytes: comma-separated retention keys (`station:KSEA`, `airport:KSEA`, `product:KHNX:WSWHNX`, `heading:SAUS31:KWBC`); an entry ending in `*` matches by prefix. At most 64 entries of at most 80 characters, none with a space. Empty: nothing is followed. Read at each cycle | no | no |
| `storage.bulletinDropClasses` | `"other"` | none | Text of at most 1312 bytes: comma-separated bulletin classes that are counted and not stored. At most 16 entries of at most 80 characters, none with a space. Read at each cycle | no | no |
| `storage.textIndexEnabled` | `true` | none | Boolean: also record every received bulletin and every GOES DCS message in the search database ([text-index.md](../modules/text-index.md)), **whatever raw files are stored** (task 386: with `storage.keepOnlyImages` on the EMWIN and DCS channels are still reassembled and decoded, and the raw files dropped). Off: nothing new is recorded and, with images only, those channels are not reassembled at all. Read at each record; the decoding of the text classes is read when a pipeline instance starts | no | no |
| `storage.textIndexFlushSeconds` | `60` | none | Integer 5 to 3600 (s; 0 is refused): new records wait in memory and are written in one transaction after this time; a power failure loses at most one interval of records. Read by the writer | no | no |
| `storage.textIndexFlushBatch` | `500` | none | Integer 1 to 10000 (records): waiting records that make the database write before the interval is over | no | no |
| `storage.textIndexBufferRecords` | `2000` | none | Integer 100 to 200000 (records): most records held in memory; when full the oldest is dropped and counted (`text_index.dropped_records`) | no | no |
| `storage.textIndexBufferMib` | `16` | none | Integer 1 to 512 (MiB): most memory the waiting records may take | no | no |
| `storage.textIndexBulletinDays` | `30` | none | Integer 0 to 3650 (days): how long a bulletin stays in the search database, from reception. 0 follows the bulletin retention tiers (the row goes with its file; counted-only bulletins are not recorded) | no | no |
| `storage.textIndexDcsDays` | `30` | none | Integer 1 to 3650 (days): how long a DCS message stays in the search database | no | no |
| `storage.textIndexMaxMib` | `1024` | none | Integer 1 to 1048576 (MiB): largest size of the search database; the oldest rows go first | no | no |
| `storage.textIndexDcsAllPlatforms` | `true` | none | Boolean: keep the GOES DCS messages of every platform. Off, only the platforms of the filter file below. The DCS files must be received at all: **Keep only images** off and **DCS files** on ([GOES HRIT reception](../user-guide/goes-hrit-reception.md#goes-dcs-messages)) | no | no |
| `storage.textIndexDcsFilterFile` | `""` | none | Text up to 1024 octets: the DCS platform filter file, one eight-digit hexadecimal address per line, `#` comments, upper or lower case; a relative path starts at the data directory; reloaded when its modification time changes. Empty: no file (with all platforms off, no message is kept) | no | no |
| `storage.minFreeMib` | `512` | none (only the file, or the Configuration page) | Integer 0 to 1073741824 (MiB, a JSON number): the free space the volume of the products must keep. Below it new products are **not stored** (counted, logged once, reception goes on, nothing is deleted); near it (less than twice) the storage shows a Warning. `0` turns the guard off ([storage.md](storage.md#disk-space-guard)). Read when a pipeline instance starts | no | no |
| `images.thumbnailSize` | `256` | none (only the file, or the Configuration page) | Integer 64 to 1024 (pixels, a JSON number): the length of the longer side of a gallery thumbnail. Thumbnails already made keep their size until they are made again (they are regenerable cache, [image gallery](../user-guide/image-gallery.md)) | no | no |
| `images.previewMaxSide` | `2048` | none (only the file, or the Configuration page) | Integer 512 to 4096 (pixels): the longest side of the preview made from every image. An image that is not larger has a preview of its own size and no zoom tiles. A change applies to the previews asked for from then on ([storage](storage.md#cache-and-renditions)) | no | no |
| `images.tileSize` | `512` | none (only the file, or the Configuration page) | `256` or `512` (pixels, a JSON number): the side of a zoom tile. Tiles made with the other size are made again when asked for | no | no |
| `images.jpegQuality` | `85` | none (only the file, or the Configuration page) | Integer 50 to 95: the JPEG quality of previews and zoom tiles. The originals are never changed | no | no |
| `images.tilesKeepDays` | `7` | none (only the file, or the Configuration page) | Integer 1 to 365 (days): the zoom tiles of an image are deleted when nobody asked for them for this long, and made again on the next request. Previews and thumbnails are kept | no | no |
| `images.animationMaxFrames` | `96` | none (only the file, or the Configuration page) | Integer 10 to 300: the most frames an image animation loads; when the range holds more, the newest ones are used. Each frame is a preview kept in the browser while the animation runs, so a phone does better with fewer | no | no |
| `images.animationFfmpegPath` | empty | none (only the file, or the Configuration page) | The absolute path of the `ffmpeg` program that makes the MP4 export of an image animation (for example `/usr/bin/ffmpeg` or `C:\Tools\ffmpeg\bin\ffmpeg.exe`); empty means none and MP4 is shown as unsupported. The program is not part of the software: see [animation-export.md](animation-export.md). A relative path or one with `..` is refused | no | no |
| `images.animationMaxExportMib` | `200` | none (only the file, or the Configuration page) | Integer 1 to 2 048 (MiB): the largest file an animation export may make; a larger one is stopped and nothing is stored | no | no |
| `images.colourFalseColour` | `false` | none (only the file, or the Configuration page) | `true` or `false`: make the false colour image (channels 02 and 13 of one scan) by itself as scans arrive, stored as an *Enhanced* version. Applies to the next image that arrives | no | no |
| `images.colourInfrared` | `false` | none (only the file, or the Configuration page) | `true` or `false`: make the enhanced infrared images (channels 07, 08, 09, 13, 14 and 15 through their Goestools gradients) by itself. Applies to the next image that arrives | no | no |
| `images.colourRegionFd`, `images.colourRegionM1`, `images.colourRegionM2` | `true` | none (only the file, or the Configuration page) | `true` or `false` each: the regions (full disk, mesoscale 1 and 2) the colour images are made for | no | no |
| `images.colourWaitMinutes` | `5` | none (only the file, or the Configuration page) | Integer 1 to 60 (minutes): how long a scan waits for its second channel before it is given up | no | no |
| `images.discardIncomplete` | `false` | none (only the file, or the Configuration page) | `true` or `false` (task 256): do not store an image that did not arrive whole. An image that closes with segments or lines missing is discarded (nothing written, indexed or rendered; counted as *Incomplete images discarded*, one log line each); off, it is stored with the missing parts filled and listed. Images already stored are not touched. Read when a pipeline starts: a change applies from the next start, and a running reception keeps what it does | no | no |
| `images.publicGallery` | `{enabled: false, title: "", products: [], maxAgeDays: 7, showStationLocation: false}` | none (only the file, or the Public gallery panel of Configuration → Images) | Object (task 274, [ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md)): `enabled` boolean; `title` up to 80 characters, no control character; `products` up to 32 distinct selectors `rule:<id>`, `channel:<id>`, `title:<text>` or `animation:<id>` (task 392: the animations the rule `<id>` makes; value 1–128 characters); `maxAgeDays` 1–365; `showStationLocation` boolean. Read at each public request | no | no |
| `images.watermark` | `{scope: "off", …}` | none (only the file) | Object (task 394, [ADR-043](../architecture/decisions/ADR-043-watermark.md)); every key is optional; keys and limits in [swr-config.md](../modules/swr-config.md#watermark-task-394). Checked and kept; **applied to still images, animations and contact sheets** (tasks 394, 395 and 397): the original is always kept unmarked and the mark is written into a separate copy; `publicGallery` makes every public route serve only the marked copy (a product without one is `404` and unlisted), `exports` marks the downloads and the exported files, `all` both; a changed mark makes the copies out of date and a low-priority thread makes them again (30 a minute), edited by the Watermark panel of Images, one Save (task 396, [user guide](../user-guide/watermark.md)) | no | no |
| `images.minimumCompletePercent` | `100` | none (only the file, or the Configuration page) | Integer 1 to 100 (percent; Advanced mode): with `images.discardIncomplete` on, an incomplete image is still kept when at least this share of its segments arrived. 100 keeps complete images only. The share counts segments received; an image whose segment count is unknown is always treated as incomplete. Kept in the file while the switch is off | no | no |
| `images.simpleTypeColour`, `…Clouds`, `…Moisture`, `…Storms`, `…SeaTemperature`, `…GroundTemperature`, `…CloudHeight` | `true` for the first three, `false` for the others | none (only the file, or the Configuration page) | The types of picture the Simple mode shows (task 452). They only show or hide: the enhancement rules say what the station makes | no | no |
| `database.backend` | `sqlite` | none (only the file, or the Configuration page) | `sqlite`, `postgresql` or `mariadb` (any case). In this version only `sqlite` is accepted: the server engines are refused with `config.not_implemented` until tasks 235 and 236. A change applies at the next start and **never moves data** (transfer: task 237); there is no fallback from a server to SQLite | yes | no |
| `database.sqliteFile` | `metadata.sqlite` | none (only the file, or the Configuration page) | Path of at most 4096 bytes, no `..` or `.` component: absolute, or relative to the data directory. Not `auth.sqlite` (the credential database, ADR-015). The previous file stays where it was | yes | no |
| `database.host` | empty | none (only the file, or the Configuration page) | Host name or address of the server, at most 253 bytes. Required for a server engine | yes | no |
| `database.port` | `0` | none (only the file, or the Configuration page) | Integer 0 to 65535; `0` is the engine's usual port | yes | no |
| `database.name` | `satwebreceiver` | none (only the file, or the Configuration page) | Database name: ASCII letters, digits and `_`, starting with a letter or `_`, at most 58 bytes (the credential database is `<name>_auth`). Required for a server engine | yes | no |
| `database.user` | empty | none (only the file, or the Configuration page) | User name, same characters, at most 63 bytes. Required for a server engine. **No password option exists**: the password is typed in the interface and kept in the owner-only file `<dataDir>/secrets/database-password`, never in this file ([ADR-024](../architecture/decisions/ADR-024-database-backends.md)) | yes | no |
| `database.tlsMode` | `verifyFull` | none (only the file, or the Configuration page) | `disable`, `require`, `verifyCa` or `verifyFull` | yes | no |
| `database.caFile` | empty (the system's certificate authorities) | none (only the file, or the Configuration page) | Path of a PEM file of certificate authorities, at most 4096 bytes, no `..` component | yes | no |
| `database.connectTimeoutSeconds` | `10` | none (only the file, or the Configuration page) | Integer 1 to 120: time limit of one connection attempt | yes | no |
| `antenna.pointing` | `{}` (nothing selected, no operator satellite) | none (the Satellite page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `target` (identifier of the satellite to point at), `magneticDeclinationDeg` (-180 to 180, east positive: the declination at the station, read from a source) with `magneticDeclinationSource` (up to 100 characters), `elevationMaskDeg` (0 to 60, default 0) and `refraction` (default `false`), the pass prediction's `passWindowHours` (1 to 168, default 48), `passMinElevationDeg` (0 to 60, default the elevation mask) and `horizonMask` (up to 36 `{azimuthDeg, elevationDeg}` points), and `satellites` (up to 16 objects with `id`, `name`, `orbit` of `geostationary` with `longitudeDegrees`, or `other` with `noradId`, and `notes`) ([pointing record](../modules/swr-config.md#pointing-record-task-109)) | no | no |
| `antenna.orbitalData` | `{}` (the network fetch is **off**, the documented default source is offered, refresh every 24 hours, elements flagged after 7 days) | none (the Orbit page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `enabled` (default `false`: no outbound request), `sources` (up to 8 objects with a unique `id`, a `name`, a `url` of `http` or `https` with no credentials and optionally the `{noradId}` placeholder, and a `format` of `tle` or `omm-json`; absent means CelesTrak, an empty list no source), `refreshHours` (1 to 168) and `warnAfterDays` (1 to 365) ([orbital data record](../modules/swr-config.md#orbital-data-record-task-110)) | no | no |
| `antenna.antenna` | `{}` (no antenna) | none (the Antenna page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `type` (`dish`, `grid`, `patchHelix`, `other`), `diameterM`, `widthM`, `heightM` (0.01 to 30 meters), `feed` (up to 64 characters), `polarization` (`linear`, `rhcp`, `lhcp`, `dual`), `mount` (`fixed`, `polar`, `azEl`), `frontEnd` (up to 12 objects with a `kind` of `lna`, `filter`, `cable` or `other` and a `description`) and `notes` (up to 500 characters) ([antenna record](../modules/swr-config.md#antenna-record-task-108)) | no | no |
| `antenna.station` | `{}` (no station) | none (the Station page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `name` (up to 64 characters), `latitude` (-90 to 90) and `longitude` (-180 to 180) in decimal degrees WGS84 (both or neither), `altitudeM` (-500 to 9000 meters), `altitudeReference` (`msl` or `ellipsoid`), `timeZone` (IANA name) and `notes` (up to 500 characters). It is personal data: it is never logged above debug level ([station record](../modules/swr-config.md#antenna-options-task-107)) | no | no |
| `monitoring.qualityHistory` | `{ "enabled": true, "prefixes": ["pipeline.", "reception."], "keepDays": 30 }` | none (only the file; the Configuration page keeps it as it is) | Object with the keys `enabled` (`true` or `false`), `prefixes` (1 to 16 distinct texts of 1 to 64 printable ASCII characters: a monitor measurement is recorded when its name starts with one of them) and `keepDays` (integer 1 to 365: days the per-minute aggregates are kept). They reach the disk every `monitoring.metricsHistory.flushMinutes`, also when that history is off. A missing key takes its default. A change applies from the next minute ([quality history](../modules/app.md#quality-history), [sizes](storage.md#reception-quality-history)) | no | no |
| `monitoring.metricsHistory` | `{ "enabled": true, "flushMinutes": 10, "keepDays": 7 }` | none (the file, or the Configuration page in the Advanced mode) | Object with `enabled` (`true` or `false`), `flushMinutes` (integer 5 to 1440: minutes between two writes of the metrics history to the data directory, `metrics/`) `keepDays` (integer 1 to 7) and the optional `series` (1 to 96 distinct names of measurements, or prefixes that end with a point such as `pipeline.`: lowercase letters, digits, `_` and `.`, at most 64 characters): only these are recorded; without the key the first 96 measurements to appear are. A name the station does not measure is accepted, because it may appear later; the Configuration page shows it as *Not measured now*. The history is kept in memory first and written only after this interval and when the station stops in order; at 10 minutes the station writes about 144 times and 3.7 MB a day (measured, [swr-monitor](../modules/swr-monitor.md#metrics-history-task-406)), and a crash loses at most the last interval. The default is proposed. A change applies from the next interval | no | no |
| `alerts.rules` | Ten rules, all disabled | none (only the file; the Configuration page keeps it as it is) | Object `{ "<rule id>": { … } }`, at most 64: see [Alert rules](#alert-rules). No restart |
| `alerts.channels` | `{ "webhook": { "enabled": false, "allowPrivate": false, "minimumSeverity": "warning", "headerName": "Authorization" }, "telegram": { "enabled": false, "minimumSeverity": "warning" }, "ntfy": { "enabled": false, "allowPrivate": false, "minimumSeverity": "warning" }, "email": { "enabled": false, "port": 465, "security": "tls", "to": [], "allowPrivate": false, "minimumSeverity": "warning" } }` | none (the file or the Alerts page) | See [Alert channels](#alert-channels). No restart |
| `alerts.noise` | `{ "repeatIntervalMinutes": 60, "groupingSeconds": 30, "quietPeriods": [], "quietMinimumSeverity": "critical" }` | none (only the file) | See [Alert rules](#alert-rules). No restart |
| `plugins.goesHritStoreLritFiles` | `true` | none (only the file, or the Configuration page) | `true` or `false`. **Compatibility alias since task 255** of the choices `storage.keepOriginalImageFiles`, `storage.keepDcsFiles` and `storage.keepOtherFiles`: it gives their value when the file does not set them (files written before those choices), and is not read otherwise. `storage.keepOnlyImages` on wins over it. Before task 255 it stored or dropped the original image files and the DCS and other files, and EMWIN products and text messages were always stored. Read when a pipeline instance starts | no | no |
| `sdr.playbackFiles` | `{}` (none) | none (the file, or the playback files editor of the Configuration page: no JSON typed) | Object `{ "<name>": { "path", "format", "sampleRate", "frequencyHz" } }`, at most 64: see [Raw playback files](#raw-playback-files). Read at startup | yes | no |
| `sdr.remoteSources` | `[]` (none) | none (the *Remote SDR sources* editor of the SDR section, or the file) | List of at most 16 receivers served over the network: see [Remote SDR sources](#remote-sdr-sources). Applied without a restart; a change that reaches a connected source is refused | no | yes |
| `sdr.devices` | `{}` (no entry) | none (the file, or the device editor of the Configuration page: no JSON typed) | Object `{ "<device identifier>": { … } }`, one entry per receiver, at most 64: see [SDR device entries](#sdr-device-entries). Written by the device manager as settings are applied; read when a device connects | no | yes |
| `satellites.selection` | `{}` (nothing selected) | none (only the file, or the Satellite Manager) | Object `{ "<pipeline id>": "<profile id>" }`: the satellite profile of each pipeline. Identifiers are lowercase letters, digits and hyphens, 1 to 64 characters; at most 64 entries. Until pipelines exist the only pipeline identifier is `default`. A profile that is not loaded is reported by the Satellite Manager and ignored. Applies without a restart | no | yes |
| `satellites.frequencyOverrides` | `{}` (every frequency as verified) | none (only the file, or the Configuration page) | Object `{ "<profile id>/<transmission id>": <hertz> }`: replaces the verified frequency of one transmission, shown as an operator override. Integer 1000000 to 40000000000; at most 64 entries. An entry that matches no loaded profile or transmission is reported and not applied. Applies without a restart | no | yes |
| `processing.profileOverrides` | `{}` (every value from the selected profile) | `SATWEBRECEIVER_PROCESSING_PROFILE_OVERRIDES` | Object `{ "<parameter>": <value> }` in the file; `parameter=value` pairs separated by commas in the variable (which replaces the whole object of the file). Each parameter of the [profile catalog](../requirements/platforms.md#profile-catalog), each value an integer inside its hard limits (a power of two for `blockSizeSamples` and `fftMaxSize`) or `true`/`false` for `mergePipelineSegments`; a parameter at most once | yes | yes |

### SDR device entries

The key of an entry is the device identifier shown by the device manager: `<driver>:sn:<serial>`
for a unit with a unique serial (it keeps it on any USB port), `<driver>:path:<connection path>`
otherwise (at most 256 bytes; letters, digits, `.`, `_`, `-` and `%` after the second `:`), or
`<protocol>:net:<source id>` for a [remote source](#remote-sdr-sources). Every option of an entry is
optional:

| Option | Default | Accepted values |
|---|---|---|
| `connectAtStartup` | `false` | `true` or `false`: connect the device when the application starts, once discovery lists it. A failure (busy, permission) is reported in the device state and not retried |
| `reconnect.enabled` | `true` | `true` or `false`: reconnect automatically after an unexpected disconnection |
| `reconnect.initialIntervalMs` | `1000` | Integer 100 to 600000: wait before the first attempt, doubled after each failed attempt |
| `reconnect.maxIntervalMs` | `30000` | Integer 100 to 600000, not below `initialIntervalMs`: longest wait between two attempts |
| `settings` | `null` | The last settings applied (below), re-applied when the device opens; `null` until the first one |
| `biasTee` | `false` | `true` or `false`: whether the Bias-T of the device is switched on when it connects and reconnects (on a unit that has one). Written only after the operator switched the Bias-T on or off. **Read the [safety note](../user-guide/sdr-configuration.md#bias-t-safety) before setting it to `true`** |
| `remoteIdentity` | absent | Remote sources only: `{ "manufacturer", "model", "serial" }` (texts of at most 128 bytes, `serial` optional), the receiver the server served last, written by the device manager only when it changes ([identity](../modules/swr-device.md#remote-sources)). Refused in the entry of a device on USB |
| `recordAtStartup` | `false` | `true` or `false`: start an IQ recording of the device when the application starts, once the device is connected (with `connectAtStartup`), with the default limits ([IQ recording](../user-guide/iq-recording.md)). Read at startup |

`settings`: `frequencyHz` (integer 1 to 40000000000, required), `sampleRate` (integer 1 to 1000000000,
required), `bandwidthHz` (integer, or `null` for the driver's choice), `gain` (required: an overall gain
`{"mode": "overall", "db": 18.0}`, named stages `{"mode": "stages", "stages": [{"stage": "lna", "db":
10.0}, {"stage": "mixer", "index": 5}]}`, each stage with either `db` or `index`, or a preset
`{"mode": "preset", "name": "linearity", "index": 10}`), `agc` (mode name, or `null` for off), `format`
(`cu8`, `cs16` or `cf32`, required) and `deviceSettings` (object of at most 64 device-specific settings,
each `true`/`false`, a number or a text of at most 64 bytes). Names are at most 64 bytes. Whether a value
suits the device is decided when it is applied: a refused value is logged and the device opens with its
defaults. The Bias-T is not part of `settings`: it is off after every connection unless `biasTee` is `true`
([policy](../modules/swr-device.md#bias-t-policy)).

The entry of a remote source has no `reconnect`: its policy is the source's own, in `sdr.remoteSources`,
and a `reconnect` block there is refused (`config.not_allowed_value`).

```json
{ "sdr": { "devices": { "airspy:sn:A74068C82F6B6D5F": {
  "connectAtStartup": true,
  "reconnect": { "enabled": true, "initialIntervalMs": 1000, "maxIntervalMs": 30000 },
  "settings": { "frequencyHz": 1694100000, "sampleRate": 3000000, "bandwidthHz": null,
    "gain": { "mode": "overall", "db": 18.0 }, "agc": null, "format": "cs16", "deviceSettings": {} }
} } } }
```

**Performance profile overrides.** The profile is selected from the detected platform at startup
([platforms.md](../requirements/platforms.md#performance-profiles)); `GET /api/v1/system/platform` shows
it with every value, its unit and its limits. Override a value only to work around a measured problem,
for example a smaller FFT on a loaded Raspberry Pi 4:

```json
{ "processing": { "profileOverrides": { "fftMaxSize": 4096, "fftMaxFramesPerSecond": 10 } } }
```

The startup log and the API list the overrides in effect.

**Port.** The default port is 8790 (it was 8787 before task 027; that port is often taken by other
local services). To use another one set `network.port` in the file or `SATWEBRECEIVER_NETWORK_PORT`;
the configuration screen (task 034) will also change it, effective after a restart.

The default address is `0.0.0.0` (every interface). The file accepts any IP address in
`network.listenAddress` and the server always uses it ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md),
[network-security.md](../security/network-security.md#listening-and-remote-access)). To reach the
server by a name, add the name to `allowedHosts`. Example:

```json
{ "network": { "listenAddress": "0.0.0.0", "allowedHosts": ["receiver.local"] } }
```

**HTTPS and reverse proxy** (task 124; guide with examples: [remote-access](../user-guide/remote-access.md)).
The station speaks HTTPS itself with a certificate it generates (and redirects plain HTTP on port 8080):

```json
{ "network": { "https": "generated", "httpRedirectPort": 8080, "allowedHosts": ["receiver.local"] } }
```

The station behind a reverse proxy on the same host, the proxy being the only client of the station:

```json
{ "network": { "listenAddress": "127.0.0.1", "allowedHosts": ["station.example.org"], "trustedProxies": ["127.0.0.1", "::1"] } }
```

The options are only in the file (no environment variable). Together they are checked by the
validation: `https` `files` needs both files as absolute paths, `httpRedirectPort` needs HTTPS and its
own port, and no trusted proxy entry may cover every address.

### Pipeline instances

`pipelines.instances` declares the pipelines of the station (task 074). Each key is the name of an
instance: lowercase letters, digits and hyphens, at most 64 bytes. Each value is an object:

| Option | Rule |
|---|---|
| `plugin` | Identifier of a registered plugin (required) |
| `pipeline` | Identifier of one of the pipelines the plugin declares (required) |
| `source` | Required, exactly one of `{ "device": "<device identifier>" }` (for example `airspy:sn:A1B2`) or `{ "file": "<name>" }` (an IQ file of the file source, see [Raw playback files](#raw-playback-files) and [IQ recording](../user-guide/iq-recording.md#playing-a-recording-back); it resolves to `file:sn:<name>`) |
| `satellite` | Satellite profile identifier, or `null` (default) |
| `parameters` | Object `{ "<stage>": { "<key>": value } }`, at most 64 stages of at most 64 values each; a value is `true`/`false`, a number or a text of at most 256 bytes. A value not given takes the default of the stage's descriptor. A whole number is accepted for a real parameter |
| `autostart` | `true` starts the instance when the application starts; `false` by default |
| `passGate` | `null` (default) or `{ "startMarginSeconds": 60, "stopMarginSeconds": 60, "recordIq": false }` (the margins each a whole number from 0 to 900, 60 when not given): start the instance that many seconds before each predicted rise of its satellite and stop it that many after the set (task 303, [pass gate](../modules/app.md#pass-gate)). `recordIq` (default `false`, written only when `true`; task 310) records the IQ of the receiver while the gate has the instance running; it needs a device source (`config.not_allowed_value` for a file). A gated instance must name its `satellite` (`config.required`) and may not also have `autostart` (`config.not_allowed_value`) |

```json
"pipelines": { "instances": {
  "weather": {
    "plugin": "example", "pipeline": "example-chain", "source": { "device": "airspy:sn:A1B2" },
    "satellite": "noaa-19", "parameters": { "filter": { "passband_hz": 50000.0 } }, "autostart": true
  }
} }
```

The file checks the shape and the limits. Whether the plugin, the pipeline and the parameters exist is
decided when the instance is built, against what the plugin declares: an instance that cannot be built
stays listed in the `Error` state with its reason (`pipeline.instance_invalid`), is logged at startup, and
never stops the application. Parameter values changed on the Pipeline Manager screen are written back to
`parameters` of the instance (atomically, through the configuration manager) and take effect at once for
live parameters, or at the next start for the others. The Configuration page edits the instances with a
table and a guided form (task 207): the plugin, the pipeline, the source, the satellite and the stage
parameters are chosen from lists the station supplies, so no JSON is typed, and an instance that is running or
starting cannot be removed there.

**Applied when saved (task 232, [ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md)).**
No restart of the application is needed. Within a fraction of a second of a save, an added instance is
registered (listed in the Pipeline Manager, `Available`) and, with `autostart`, started as soon as its source
is connected and configured (waiting up to two minutes, as at startup); a changed instance that is not running
is registered again with the saved definition; a removed instance that is not running is unregistered. A
renamed instance is a removal and an addition. An instance that is running, recovering or ended by a failure
(under a supervisor) is never stopped by a save: it keeps its definition, is marked *restart needed*
(`restartNeeded` in `GET /api/v1/pipelines`), and takes the saved definition when it is restarted, stopped,
or started again from the Pipeline Manager; a removed one disappears when it stops. Saving its definition in
effect again clears the mark. The application logs what each save changed (`Pipeline` category).

**Pass-gated reception (task 303).** For a satellite that is not geostationary (Meteor-M), `passGate` replaces `autostart`: the
application predicts the passes over the registered station from the stored orbital elements and starts the instance before each
one and stops it after it. Nothing is started while the station location is missing, no elements are stored for the satellite, or
the elements are older than `antenna.orbitalData.warnAfterDays`; the log (`Pipeline` category) says why (`passgate.*`). Each gated
reception keeps its predicted pass in the reception history. The Configuration page offers it as *Start and stop with the passes
of the satellite*, with the two margins.

**Connecting the source on demand (task 234).** When an instance starts (from the Pipeline Manager, or by `autostart`
after a save) and its source device is listed by discovery but not connected, the application connects it with the
settings stored in `sdr.devices` (the Bias-T only if the operator chose it), so a reception saved from the interface
needs no restart. A device that is connecting, connected, reconnecting, lost or failed is left alone, and a failed open
is not retried by the start (it is reported in the device state and in the instance error
`pipeline.source_not_ready`). The log (`Pipeline` category) says "source connected for a reception that needs it".

**Headless operation.** Reception runs without the interface from this file alone: the device of the
`source` must have `connectAtStartup` and its `settings` in [`sdr.devices`](#sdr-device-entries) (an IQ file
too), and the instance `autostart`. After the devices are discovered the application waits up to two minutes
for the source to be connected and configured, then builds and starts the instance; the state is in the log
(`Pipeline` category) and in `GET /api/v1/pipelines`. One source feeds one instance at a time: a second
instance on the same source is refused with the first one's name. A pipeline that ends at the product sink
needs the product storage of the images milestone and is refused (`pipeline.sink_missing`) until then.

### Remote SDR sources

`sdr.remoteSources` (task 280, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)) lists
receivers served over the network. Each one is a device of the device manager, identified
`<protocol>:net:<id>` (for example `rtltcp:net:roof`), listed whether its host is on or not, and kept
connected without an operator ([swr-device.md](../modules/swr-device.md#remote-sources)). Nothing secret is
stored; the protocols have neither authentication nor encryption (a VPN or an SSH tunnel for a host outside
the local network). A list of at most 16 objects:

| Option | Default | Accepted values |
|---|---|---|
| `id` | required | `[a-z0-9][a-z0-9-]{0,31}`, unique in the list. Kept when host or port change |
| `name` | required | 1 to 64 characters, no control character: the name shown to the operator |
| `protocol` | required | `rtltcp` or `spyserver`. Another value is refused. Changing it makes another device |
| `host` | required | A DNS name (labels of letters, digits and hyphens, at most 253 bytes), an IPv4 literal or an IPv6 literal with or without brackets. No scheme, path, user or port |
| `port` | required | Integer 1 to 65535 (rtl_tcp usually 1234, SpyServer 5555) |
| `connectTimeoutMs` | `5000` | Integer 1000 to 30000: name resolution and connection together |
| `inactivityTimeoutMs` | `5000` | Integer 1000 to 60000: silence after which a connected source is lost |
| `reconnect.enabled` | `true` | `true` or `false`. Off, a network failure at Connect is `Failed` and a loss `Lost` |
| `reconnect.initialIntervalMs` | `2000` | Integer 500 to 3600000: wait before the first attempt, doubled after each failure |
| `reconnect.maxIntervalMs` | `60000` | Integer 500 to 3600000, not below `initialIntervalMs` |
| `options` | `{}` | Only the keys the protocol declares: `rtltcp.biasTeeFork` (`true`/`false`: the server is the RTL-SDR Blog fork that powers the Bias-T, task 281), `spyserver.format` (`cu8` or `cs16`, task 282) |

The SDR section of the Configuration page edits the list (task 283, Advanced mode): a table with *Edit*, *Test
connection* and *Remove*, and a form with the protocol's own options only, the reconnection policy (times in seconds)
and an **estimate** of the bandwidth for a chosen sample rate (rtl_tcp: rate × 2 bytes; SpyServer: the rate divided by
the decimation × 2 bytes as `cu8` or 4 as `cs16`), always marked as an estimate. The test opens the **saved** source
once (the button is disabled while the row differs from what is saved) and reports what the server greets with or why
it cannot be reached ([API](../modules/swr-api.md#remote-sdr-sources)). A guide for the operator:
[remote-sources.md](../user-guide/remote-sources.md).

Every invalid entry is refused with its path (for example `sdr.remoteSources.0.host`).
**Live changes:** the list is read again at each scan and at each connection, so an added source is
listed at once after a save from the API (a rescan is requested) and within one scan interval after a file
reload; a source nobody owns may be edited or removed at once; the name and the reconnection policy of a
connected source apply at once. Removing a connected source, or changing its host, port, protocol, timeouts
or options, is refused by the API with `device.remote_source_in_use` (disconnect it first); a file edited
before a restart is used at the source's next connection. The settings, the Bias-T choice and
`connectAtStartup` of a source stay in its [`sdr.devices`](#sdr-device-entries) entry. A source whose
protocol has no driver in the running build is not listed and is logged once at startup (the `rtltcp` and
`spyserver` drivers, tasks 281 and 282, are in the default build).

```json
{ "sdr": {
  "remoteSources": [
    { "id": "roof", "name": "Roof dish", "protocol": "rtltcp", "host": "station.lan", "port": 1234 },
    { "id": "mast", "name": "Mast", "protocol": "spyserver", "host": "192.168.1.40", "port": 5555,
      "reconnect": { "enabled": true, "initialIntervalMs": 2000, "maxIntervalMs": 600000 },
      "options": { "spyserver.format": "cs16" } }
  ],
  "devices": { "rtltcp:net:roof": { "connectAtStartup": true } }
} }
```

### Alert rules

The station evaluates the enabled rules and keeps the alerts in a history of at most 10 000 alerts, the ended ones for 90 days
([app.md](../modules/app.md#alerts)); a changed rule applies without a restart. Every source below is evaluated; the measurements are read every
5 seconds, so a duration shorter than that is read as that. They are shown, and the rules edited, on the
Alerts page; they are sent outside only by the [channels](#alert-channels) that are on.

`alerts.rules` is an object `{ "<rule id>": { … } }` of at most 64 rules; the identifier has lowercase letters, digits
and hyphens. Alerts only inform: a rule has no action.

| Key | Default | Accepted |
|---|---|---|
| `source` | required | One of the sources below |
| `condition` | required | The condition of the source |
| `threshold` | required for `above`, `below` and `absent`, refused for the others | A number in the range of the source, in its unit |
| `forSeconds` | `0` | 0 to 86400: how long the condition must hold before the rule fires; only 0 for `occurs` and `absent` |
| `severity` | `warning` | `information`, `warning`, `critical` |
| `enabled` | `false` | `true` or `false` |

| Source | Condition | Threshold | Meaning |
|---|---|---|---|
| `device.disconnected` | `active` | — | A receiver in use was lost and is not back |
| `module.warning`, `module.error` | `active` | — | The station is in `Warning` or worse; in `Error` |
| `pipeline.warning`, `pipeline.error` | `active` | — | A pipeline is in `Warning` or worse; in `Error` |
| `pipeline.lock_lost` | `active` | — | A running pipeline has no lock |
| `reception.sample_loss` | `above` | 0 to 10^12 samples/min | Samples lost in the last 60 seconds |
| `reception.buffer_overruns` | `above` | 0 to 10^9 blocks/min | Buffer overruns in the last minute |
| `signal.mer` | `below` | -20 to 60 dB | Modulation error ratio while locked |
| `signal.channel_error_rate` | `above` | 0 to 100 % | Channel error rate (an estimate) |
| `products.received` | `absent` | 1 to 43200 min | No product arrived for this long while a pipeline was processing; the time does not count while none is |
| `storage.low_space`, `storage.critical_space` | `active` | — | A volume passed its warning, or its error, threshold |
| `storage.used` | `above` | 0 to 100 % | Used share of a volume |
| `storage.retention_executed` | `occurs` | — | The retention removed products |
| `system.temperature` | `above` | -40 to 150 °C | Processor temperature, where the platform reports it |
| `system.cpu`, `system.memory` | `above` | 0 to 100 % | Processor use, memory in use |
| `security.sign_in_failed` | `above` | 0 to 10000 attempts/min | Failed sign-ins of one client address in the last minute |
| `security.lockout` | `occurs` | — | Sign-in from an address was refused after repeated failures (at most once per address and minute) |
| `configuration.changed` | `occurs` | — | The configuration changed |
| `backup.failed` | `occurs` | — | A backup could not be made |
| `alert.delivery_failed` | `occurs` | — | A channel could not deliver an alert, after its last attempt |

Without `rules` the station has ten rules, **all disabled**: `receiver-lost` (60 s, critical), `pipeline-error` (30 s,
critical), `lock-lost` (300 s), `sample-loss` (above 0 for 60 s), `no-products` (120 min), `low-storage`,
`high-temperature` (above 80 °C for 300 s), `sign-in-failures` (above 5 per minute), `backup-failed` and `delivery-failed`, the others
with severity `warning`. A file that has `rules` has exactly those; `{}` is none.

`alerts.noise` limits repetition; a missing key takes its default:

| Key | Default | Accepted |
|---|---|---|
| `repeatIntervalMinutes` | `60` | 0 to 10080: minutes between repeats of an alert that stays active, and least time before one that cleared is raised again; 0 never repeats and sets no such limit ([noise control](../modules/swr-alert.md#noise-control)) |
| `groupingSeconds` | `30` | 0 to 3600: alerts of one rule in this window are joined, so each one waits for it; 0 joins none |
| `quietPeriods` | `[]` | At most 8 objects `{ "from": "22:00", "to": "07:00", "days": ["mon", …] }`, in the time zone of the station (`antenna.station.timeZone`; UTC, with a warning in the log, when it is not set or not known). `to` earlier than `from` ends on the next day, equal is refused; `days` (`mon` to `sun`, default all) are those on which the window starts |
| `quietMinimumSeverity` | `critical` | Least severity that passes during a quiet period |

```json
"alerts": { "rules": { "hot": { "source": "system.temperature", "condition": "above", "threshold": 75,
  "forSeconds": 120, "severity": "critical", "enabled": true } } }
```

### Alert channels

`alerts.channels.webhook` sends each alert (raised, repeated, ended) as a JSON message ([format](../modules/swr-alert.md#webhook-message))
in an HTTP `POST` to one address. Off by default.

| Key | Default | Accepted |
|---|---|---|
| `enabled` | `false` | `true` needs `url` |
| `url` | none | `http://` or `https://`, at most 2048 bytes, without user, password or fragment |
| `allowPrivate` | `false` | `true` allows an address of this computer or of the local network. Link-local addresses (with the metadata address of cloud providers), multicast and reserved ones are always refused |
| `minimumSeverity` | `warning` | Least severity sent: `information`, `warning`, `critical` |
| `headerName` | `Authorization` | Name of the header that carries the secret, when one is set |

- **Secret.** It is not in this file: it is set on the Alerts page (or `PUT /api/v1/alerts/channels/webhook/secret`), is kept in the
  credential store and is sent as the whole value of the header, for example `Bearer …`. It stays when the address changes.
  Who has `config.view` reads the `url`, so a token belongs in the secret, not in the address. With `http://` both
  travel unprotected.
- **Failures.** A temporary failure is tried up to four times in about six minutes; redirects are not followed. The outcome is on
  the Alerts page and, with a rule on `alert.delivery_failed`, an alert.
- **Backup.** The credential store is not in a backup: set the secret again after a restore on another station.

`alerts.channels.telegram` (task 320) sends each alert as a message from a Telegram bot of the operator to one chat. Off by default. The host
is fixed (`api.telegram.org`, HTTPS): no setting names another one.

| Key | Default | Accepted |
|---|---|---|
| `enabled` | `false` | `true` needs `chatId` |
| `chatId` | none | A number, negative for a group or channel (`-1001234567890`), or `@name` of a public channel; at most 64 bytes |
| `minimumSeverity` | `warning` | `information`, `warning`, `critical` |

- **Token.** The token of the bot is not in this file: it is set on the Alerts page (or `PUT /api/v1/alerts/channels/telegram/secret`) and kept in
  the credential store. The file refuses a `token` key. The messages are in the language of the interface; a refusal for flood control is waited for.
- **Backup.** As for the webhook: set the token again after a restore on another station.

`alerts.channels.ntfy` (task 321) publishes each alert as a push notification to one topic of an ntfy server, public or self-hosted. Off by default.

| Key | Default | Accepted |
|---|---|---|
| `enabled` | `false` | `true` needs `url` and `topic` |
| `url` | none | `http://` or `https://` address of the server, optionally with a path, without user name, password or query; at most 2048 bytes |
| `topic` | none | Letters, digits, `_` and `-`; at most 64 bytes |
| `allowPrivate` | `false` | `true` allows a server on this computer or in the local network (ADR-039) |
| `minimumSeverity` | `warning` | `information`, `warning`, `critical` |

- **Token.** The access token (only for a topic that needs a sign-in) is not in this file: it is set on the Alerts page (or `PUT /api/v1/alerts/channels/ntfy/secret`)
  and kept in the credential store. The file refuses a `token` key. The topic is readable with `config.view` and left out of the diagnostic bundle.
- **Backup.** As for the webhook: set the token again after a restore on another station.

`alerts.channels.email` (task 319) sends each alert as a plain-text e-mail through an SMTP server. Off by default.

| Key | Default | Accepted |
|---|---|---|
| `enabled` | `false` | `true` needs `host`, `from` and at least one address in `to` |
| `host` | none | Host name, IPv4 or IPv6 address of the server; at most 253 bytes |
| `port` | `465` | 1 to 65535; usually 465 with `tls` and 587 with `starttls` |
| `security` | `tls` | `tls` (from the first byte), `starttls` (the message is not sent if the server does not offer it) or `none`: no protection, only with `allowPrivate`, only to an address on this computer or in the local network, and without `username` |
| `username` | none | At most 256 bytes; without it there is no sign-in |
| `from` | none | One plain address (`name@host`, ASCII, no display name); at most 254 bytes |
| `to` | `[]` | Up to 10 such addresses; every one sees the others |
| `allowPrivate` | `false` | `true` allows a server on this computer or in the local network (ADR-039) |
| `minimumSeverity` | `warning` | `information`, `warning`, `critical` |

- **Password.** It is not in this file: it is set on the Alerts page (or `PUT /api/v1/alerts/channels/email/secret`) and kept in the
  credential store. The file refuses a `password` key. The server, the user name and the addresses are readable with `config.view` and left out of the diagnostic bundle.
- **Certificate.** It must be valid for `host` and issued by a public authority (the compiled-in Mozilla roots): a server with a certificate of its own is refused.
- **Backup.** As for the webhook: set the password again after a restore on another station.

### Raw playback files

`sdr.playbackFiles` declares third-party raw IQ files (without SigMF metadata) for the IQ file source
(task 198). Each key is the name of the file as a receiver (`file:sn:<name>`): letters, digits, `.`, `_`
and `-`, at most 128 bytes. Each value is an object with all four options:

| Option | Rule |
|---|---|
| `path` | Text of at most 4096 bytes, absolute or relative to the data directory |
| `format` | `cu8`, `cs16` (little-endian) or `cf32` (little-endian) |
| `sampleRate` | Integer, 1 to 1 000 000 000 samples per second |
| `frequencyHz` | Integer, 0 to 40 000 000 000 hertz (the center frequency of the recording) |

```json
"sdr": { "playbackFiles": {
  "noaa19": { "path": "playback/noaa19.raw", "format": "cs16", "sampleRate": 2048000, "frequencyHz": 137100000 }
} }
```

Unknown options and entries beyond 64 are refused. The file must lie inside the `recordings` or `playback`
folder of the data directory; a declared file outside them (or missing) is not played and is logged once at
startup. The option is read at startup: restart after changing it.

### Settings not in the file yet

These values are in use but fixed in this version; each enters the file with the task that makes it
configurable, in the section shown:

| Value | Where it is today | Future key |
|---|---|---|
| Log rotation (5 MiB per file, 5 files kept) | Built-in default of the logging module ([swr-logging](../modules/swr-logging.md)) | `general` |
| Interface theme | Preference of each browser ([frontend](../modules/frontend.md)) | `interface` (station default) |
| IQ recording limits (4 GiB and 1 hour per recording, 512 MiB of free space kept; a request may ask for smaller or larger limits within 1 MiB to 1 TiB and 1 s to 24 h) | Built-in defaults of the recorder ([swr-dsp](../modules/swr-dsp.md#iq-recording)) | `storage` |

## Validation

Every document is validated as a whole before it is used: when the application starts, and before any
later change is applied or saved. An invalid document is rejected with one error per offending field
(its path, a stable code and the limits) and **nothing of it takes effect**; the file on disk is not
changed. Warnings do not block the document and are reported.

The limits are the ones in the options table; the rules that are not a limit of one option are:

- **Structure:** valid JSON, at most 1 MiB, `schemaVersion` the current version, no unknown key.
- **Paths** (`general.dataDir`): not empty, at most 4096 bytes, no NUL, no `..` and no `.` component.
  The resolved path must be absolute (the default `data` is resolved against the working directory),
  must not be the file system root and must not be the directory that holds the executable.
- **Lists:** at most 64 entries; entries are validated one by one and reported as
  `network.allowedHosts[2]`.

Rules for options added by later tasks (thresholds where the warning level must be reached before the
critical one, unique identifiers, references to other entries) are documented with those options.
Error codes: [swr-config](../modules/swr-config.md#validation-issue-codes). A startup that stops
because of validation prints one line per error on standard error and in the log and ends with exit
code 3.

## Precedence

Command line, then environment variable, then file, then default. The log at startup shows each
effective setting with its origin (`default`, `file`, `environment`, `command line`), then the schema
version and the revision of the document (`configuration ready`). A variable with the
`SATWEBRECEIVER_` prefix that is not listed here is ignored with a warning. The variables of options
removed by a schema version (`SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE` and
`SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS`, version 2) are ignored too, with a warning that
names the removed option; they never stop the startup.

## Schema versions and migration

- A file without `schemaVersion` is read as the oldest version, 1.
- A file of an older version is migrated by an ordered chain of steps (version N to N+1) before it is
  read; the original is preserved as `satwebreceiver.v<N>.json` and the migrated document is written
  ([recovery.md](recovery.md#older-schema-version)).
- A file of a **newer** version than the application supports is not read and never migrated down: it
  is preserved as an invalid file and the previous good copy or the defaults are used, with the reason
  "written by a newer version" ([recovery.md](recovery.md#invalid-configuration)).

Rule for schema changes (stable contract):

- Adding an option with a default: no new version and no migration step; the option is added to the
  tables above.
- Renaming or removing an option, or changing its type or meaning: `schemaVersion` is incremented, a
  migration step is added, with a sample file of the old version under `tests/data/config/` and a
  test.

| Version | Introduced by | Change |
|---|---|---|
| 1 | Tasks 017 and 027 | First schema: `general`, `network`, eleven sections without options (options added since carry defaults and need no version: the last, `monitoring.qualityHistory` of task 226) |
| 2 | Task 116 | Removes `network.allowUnauthenticatedRemote` and `network.allowedClientNetworks`, the remote access without authentication of [ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md), ended by authentication. The step from version 1 drops both keys from `network` and changes nothing else; the listening address is kept, and the server decides at startup whether it can be used. In a version 2 document the two keys are unknown keys |

## Errors

A malformed file, a newer schema version, an unknown key or an invalid value in the **file** does not
stop the startup: the file is preserved and replaced, and every problem (position, or key and rule) is
logged as a warning and kept in the recovery record ([recovery.md](recovery.md#invalid-configuration)).
A file that **cannot be read**, or an invalid **command-line or environment** value, stops the startup
with exit code 3 and a message naming the file, or the key, where the value came from and the accepted
values; nothing is changed. Exit codes: [app.md](../modules/app.md#exit-codes).
