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

A top-level `schemaVersion` (integer, current version **1**) and 14 sections, one object each, with
`camelCase` keys. Every option has a default: a missing file, a missing section or a missing key
yields it. The complete default document, as the application writes it:

```json
{
  "schemaVersion": 1,
  "general": { "dataDir": "data", "logLevel": "information" },
  "network": {
    "listenAddress": "127.0.0.1",
    "port": 8790,
    "allowUnauthenticatedRemote": false,
    "allowedClientNetworks": ["127.0.0.0/8", "::1/128", "10.0.0.0/8", "172.16.0.0/12",
      "192.168.0.0/16", "169.254.0.0/16", "fc00::/7", "fe80::/10"],
    "allowedHosts": []
  },
  "interface": {}, "security": {},
  "sdr": { "scanIntervalSeconds": 3, "simulatedDevicesEnabled": false,
    "maxConnectedDevices": 1, "devices": {} },
  "satellites": {}, "antenna": {}, "pipelines": {},
  "processing": {}, "storage": { "productsDir": "products", "minFreeMib": 512, "keepOnlyImages": true, "retentionPolicies": {}, "retentionIntervalMinutes": 60 }, "images": { "thumbnailSize": 256, "previewMaxSide": 2048, "tileSize": 512, "jpegQuality": 85, "tilesKeepDays": 7, "animationMaxFrames": 96, "animationFfmpegPath": "", "animationMaxExportMib": 200 }, "monitoring": {},
  "plugins": { "goesHritStoreLritFiles": true }
}
```

A section that is present must be an object. Unknown keys, inside a section or at the top level, are
**errors**: a mistyped key is reported instead of silently falling back to a default. See
[Validation](#validation).

## Sections

| Section | Purpose | Options in this version |
|---|---|---|
| `general` | Data directory and logging | `dataDir`, `logLevel` |
| `network` | Listening address, port, remote access controls | `listenAddress`, `port`, `allowUnauthenticatedRemote`, `allowedClientNetworks`, `allowedHosts` |
| `interface` | Web interface defaults | `language` |
| `security` | Authentication and sessions (never secrets) | none yet |
| `sdr` | Receivers and their parameters | `scanIntervalSeconds`, `simulatedDevicesEnabled`, `maxConnectedDevices`, `devices`, `playbackFiles` |
| `satellites` | Satellite selection and frequency corrections | `selection`, `frequencyOverrides` |
| `antenna` | Station and antenna alignment | none yet |
| `pipelines` | Reception pipeline instances | `instances` |
| `processing` | Decoding and image processing; performance profile overrides | `profileOverrides` |
| `storage` | Where products are written, the free space they must keep, which kinds are stored, and the retention policies | `productsDir`, `minFreeMib`, `keepOnlyImages`, `keepOriginalImageFiles`, `keepEmwinText`, `keepEmwinGraphics`, `keepTextMessages`, `keepDcsFiles`, `keepOtherFiles`, `retentionPolicies`, `retentionIntervalMinutes` |
| `database` | Database engine of the metadata and histories, and how to reach it ([ADR-024](../architecture/decisions/ADR-024-database-backends.md)) | `backend`, `sqliteFile`, `host`, `port`, `name`, `user`, `tlsMode`, `caFile`, `connectTimeoutSeconds` |
| `images` | Image products | none yet |
| `monitoring` | System monitor and the reception quality history | `qualityHistory` |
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
| `network.listenAddress` | `127.0.0.1` | `SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS` | IPv4 or IPv6 address (not a host name) | yes | no |
| `network.port` | `8790` | `SATWEBRECEIVER_NETWORK_PORT` | Integer 1 to 65535 (a JSON number in the file) | yes | no |
| `network.allowUnauthenticatedRemote` | `false` | `SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE` | `true` or `false` (a JSON boolean in the file). Allows a listen address that is not a loopback address while authentication does not exist | yes | no |
| `network.allowedClientNetworks` | loopback, private and link-local ranges (`127.0.0.0/8`, `::1/128`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `fc00::/7`, `fe80::/10`) | `SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS` | List of networks in CIDR notation (`192.168.1.0/24`; a bare address is one host): a JSON array of texts in the file, comma-separated in the variable. At most 64 entries; an empty list serves nobody. Used only while `allowUnauthenticatedRemote` is on | yes | no |
| `network.allowedHosts` | none | `SATWEBRECEIVER_NETWORK_ALLOWED_HOSTS` | List of host names (letters, digits, hyphens and dots, at most 253 bytes each) accepted in the `Host` header besides `localhost` and the loopback addresses; same list format. Needed to reach the server by a name, for example `receiver.local` | yes | no |
| `interface.language` | `en` | none (only the file, or the Configuration page) | `en` or `pt-BR` (any case). The language of the web interface, kept on the server so every browser that opens the station shows it; applies at once when saved from the interface | no | no |
| `sdr.scanIntervalSeconds` | `3` | none (only the file, or the Configuration page) | Integer 1 to 60 (seconds, a JSON number): how often the device manager searches the receivers for plugged and removed devices | yes | no |
| `sdr.simulatedDevicesEnabled` | `false` | none (only the file, or the Configuration page) | `true` or `false` (a JSON boolean). Lists the units of the simulated driver (demonstration and tests), always flagged as simulated | yes | no |
| `sdr.maxConnectedDevices` | `1` | none (only the file, or the Configuration page) | Integer 1 to 8: how many receivers the device manager may have connected at the same time; a further Connect is refused | yes | no |
| `pipelines.instances` | `{}` (no instance) | none (the file, or the reception editor of the Configuration page: no JSON typed, [guide](../user-guide/creating-a-reception.md)) | Object `{ "<name>": { "plugin", "pipeline", "source", "satellite", "parameters", "autostart" } }`, at most 32: see [Pipeline instances](#pipeline-instances). Applied when saved (task 232); a running instance is marked *restart needed* | no | yes |
| `storage.productsDir` | `products` | none (only the file, or the Configuration page) | Path of at most 4096 bytes, no `..` or `.` component: **absolute**, or **relative to the data directory** (a relative value stays inside it). Refused: the file system root, the directory of the executable, a system directory (`/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/proc`, `/sbin`, `/sys`, `/usr`, `C:\Windows`, `C:\Program Files`) and, on Windows, a rooted or drive-relative path such as `\x` or `C:x`. Where received products are written (`<dir>/<satellite>/<YYYY>/<MM>/<DD>/<type>/`, [storage.md](storage.md)); the temporary area and the other areas stay in the data directory. Read when a pipeline instance starts and applied when no other reception is running: saved while receptions run, it applies when they have all stopped and the next one starts. Products already written are **not moved**: they stay in the previous folder. The storage monitor follows the folder in force at startup | no | no |
| `storage.keepOnlyImages` | `true` | none (only the file, or the Configuration page: the *Keep only images* switch of Storage) | `true` or `false`. On: only the satellite images (`image-abi`, `image-nws`, `image-other`) and what the image tasks make from them are stored; every other kind (EMWIN text and graphics, text messages and their renditions, DCS, other files, the original LRIT files of the images) is **dropped as it arrives, before it is decoded, and never written** ([what is dropped and where](../modules/swr-plugin-goes-hrit.md#images-only-reception)). It wins over every `storage.keep*` choice below and over `plugins.goesHritStoreLritFiles`. **Change of default (task 255):** a file without the option means `true`, so a station upgraded from an earlier version stops storing the other kinds at its next pipeline start; nothing already stored is deleted or hidden (retention: [retention.md](retention.md)). Read when a pipeline instance starts | no | no |
| `storage.keepOriginalImageFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds of the Configuration page, Advanced mode) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the original LRIT files of the images (`lrit-image`). When the file does not give it, it takes `plugins.goesHritStoreLritFiles` (compatibility alias). Read when a pipeline instance starts | no | no |
| `storage.keepEmwinText` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the EMWIN text products (`emwin-text`). Read when a pipeline instance starts | no | no |
| `storage.keepEmwinGraphics` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the EMWIN graphics (`emwin-graphic`, weather charts, not satellite images). Read when a pipeline instance starts | no | no |
| `storage.keepTextMessages` | `true` | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the text messages (`text-nws`, `text-gts`, `text-admin`) and their renditions (`text-rendition`). Read when a pipeline instance starts | no | no |
| `storage.keepDcsFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the DCS files (`unhandled-dcs`). When the file does not give it, it takes `plugins.goesHritStoreLritFiles`. Read when a pipeline instance starts | no | no |
| `storage.keepOtherFiles` | the value of `plugins.goesHritStoreLritFiles` (`true`) | none (only the file, or the list of kinds) | `true` or `false`, read only when `storage.keepOnlyImages` is `false`: store the other files (`unhandled-other`, `emwin-unknown`: kinds the station does not decode). When the file does not give it, it takes `plugins.goesHritStoreLritFiles`. Read when a pipeline instance starts | no | no |
| `storage.retentionPolicies` | `{}` (no policy: nothing is ever deleted) | none (only the file, or the retention panel of the Configuration page) | Object of at most 32 policies by identifier; shape, rules and the enabling rule in [retention.md](retention.md#policies). Read at each evaluation | no | no |
| `storage.retentionIntervalMinutes` | `60` | none | Integer 5 to 10080 (minutes): the interval of the scheduled evaluation of the enabled policies. Read before each wait | no | no |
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
| `images.minimumCompletePercent` | `100` | none (only the file, or the Configuration page) | Integer 1 to 100 (percent; Advanced mode): with `images.discardIncomplete` on, an incomplete image is still kept when at least this share of its segments arrived. 100 keeps complete images only. The share counts segments received; an image whose segment count is unknown is always treated as incomplete. Kept in the file while the switch is off | no | no |
| `database.backend` | `sqlite` | none (only the file, or the Configuration page) | `sqlite`, `postgresql` or `mariadb` (any case). In this version only `sqlite` is accepted: the server engines are refused with `config.not_implemented` until tasks 235 and 236. A change applies at the next start and **never moves data** (transfer: task 237); there is no fallback from a server to SQLite | yes | no |
| `database.sqliteFile` | `metadata.sqlite` | none (only the file, or the Configuration page) | Path of at most 4096 bytes, no `..` or `.` component: absolute, or relative to the data directory. Not `auth.sqlite` (the credential database, ADR-015). The previous file stays where it was | yes | no |
| `database.host` | empty | none (only the file, or the Configuration page) | Host name or address of the server, at most 253 bytes. Required for a server engine | yes | no |
| `database.port` | `0` | none (only the file, or the Configuration page) | Integer 0 to 65535; `0` is the engine's usual port | yes | no |
| `database.name` | `satwebreceiver` | none (only the file, or the Configuration page) | Database name: ASCII letters, digits and `_`, starting with a letter or `_`, at most 58 bytes (the credential database is `<name>_auth`). Required for a server engine | yes | no |
| `database.user` | empty | none (only the file, or the Configuration page) | User name, same characters, at most 63 bytes. Required for a server engine. **No password option exists**: the password is typed in the interface and kept in the owner-only file `<dataDir>/secrets/database-password`, never in this file ([ADR-024](../architecture/decisions/ADR-024-database-backends.md)) | yes | no |
| `database.tlsMode` | `verifyFull` | none (only the file, or the Configuration page) | `disable`, `require`, `verifyCa` or `verifyFull` | yes | no |
| `database.caFile` | empty (the system's certificate authorities) | none (only the file, or the Configuration page) | Path of a PEM file of certificate authorities, at most 4096 bytes, no `..` component | yes | no |
| `database.connectTimeoutSeconds` | `10` | none (only the file, or the Configuration page) | Integer 1 to 120: time limit of one connection attempt | yes | no |
| `antenna.pointing` | `{}` (nothing selected, no operator satellite) | none (the Satellite page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `target` (identifier of the satellite to point at), `magneticDeclinationDeg` (-180 to 180, east positive: the declination at the station, read from a source) with `magneticDeclinationSource` (up to 100 characters), `elevationMaskDeg` (0 to 60, default 0) and `refraction` (default `false`), and `satellites` (up to 16 objects with `id`, `name`, `orbit` of `geostationary` with `longitudeDegrees`, or `other` with `noradId`, and `notes`) ([pointing record](../modules/swr-config.md#pointing-record-task-109)) | no | no |
| `antenna.orbitalData` | `{}` (the network fetch is **off**, the documented default source is offered, refresh every 24 hours, elements flagged after 7 days) | none (the Orbit page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `enabled` (default `false`: no outbound request), `sources` (up to 8 objects with a unique `id`, a `name`, a `url` of `http` or `https` with no credentials and optionally the `{noradId}` placeholder, and a `format` of `tle` or `omm-json`; absent means CelesTrak, an empty list no source), `refreshHours` (1 to 168) and `warnAfterDays` (1 to 365) ([orbital data record](../modules/swr-config.md#orbital-data-record-task-110)) | no | no |
| `antenna.antenna` | `{}` (no antenna) | none (the Antenna page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `type` (`dish`, `grid`, `patchHelix`, `other`), `diameterM`, `widthM`, `heightM` (0.01 to 30 meters), `feed` (up to 64 characters), `polarization` (`linear`, `rhcp`, `lhcp`, `dual`), `mount` (`fixed`, `polar`, `azEl`), `frontEnd` (up to 12 objects with a `kind` of `lna`, `filter`, `cable` or `other` and a `description`) and `notes` (up to 500 characters) ([antenna record](../modules/swr-config.md#antenna-record-task-108)) | no | no |
| `antenna.station` | `{}` (no station) | none (the Station page of Antenna Alignment; the Configuration page keeps it as it is) | Object with the optional keys `name` (up to 64 characters), `latitude` (-90 to 90) and `longitude` (-180 to 180) in decimal degrees WGS84 (both or neither), `altitudeM` (-500 to 9000 meters), `altitudeReference` (`msl` or `ellipsoid`), `timeZone` (IANA name) and `notes` (up to 500 characters). It is personal data: it is never logged above debug level ([station record](../modules/swr-config.md#antenna-options-task-107)) | no | no |
| `monitoring.qualityHistory` | `{ "enabled": true, "prefixes": ["pipeline.", "reception."], "keepDays": 30 }` | none (only the file; the Configuration page keeps it as it is) | Object with the keys `enabled` (`true` or `false`), `prefixes` (1 to 16 distinct texts of 1 to 64 printable ASCII characters: a monitor measurement is recorded when its name starts with one of them) and `keepDays` (integer 1 to 365: days the per-minute aggregates are kept). A missing key takes its default. A change applies from the next minute ([quality history](../modules/app.md#quality-history), [sizes](storage.md#reception-quality-history)) | no | no |
| `plugins.goesHritStoreLritFiles` | `true` | none (only the file, or the Configuration page) | `true` or `false`. **Compatibility alias since task 255** of the choices `storage.keepOriginalImageFiles`, `storage.keepDcsFiles` and `storage.keepOtherFiles`: it gives their value when the file does not set them (files written before those choices), and is not read otherwise. `storage.keepOnlyImages` on wins over it. Before task 255 it stored or dropped the original image files and the DCS and other files, and EMWIN products and text messages were always stored. Read when a pipeline instance starts | no | no |
| `sdr.playbackFiles` | `{}` (none) | none (the file, or the playback files editor of the Configuration page: no JSON typed) | Object `{ "<name>": { "path", "format", "sampleRate", "frequencyHz" } }`, at most 64: see [Raw playback files](#raw-playback-files). Read at startup | yes | no |
| `sdr.devices` | `{}` (no entry) | none (the file, or the device editor of the Configuration page: no JSON typed) | Object `{ "<device identifier>": { … } }`, one entry per receiver, at most 64: see [SDR device entries](#sdr-device-entries). Written by the device manager as settings are applied; read when a device connects | no | yes |
| `satellites.selection` | `{}` (nothing selected) | none (only the file, or the Satellite Manager) | Object `{ "<pipeline id>": "<profile id>" }`: the satellite profile of each pipeline. Identifiers are lowercase letters, digits and hyphens, 1 to 64 characters; at most 64 entries. Until pipelines exist the only pipeline identifier is `default`. A profile that is not loaded is reported by the Satellite Manager and ignored. Applies without a restart | no | yes |
| `satellites.frequencyOverrides` | `{}` (every frequency as verified) | none (only the file, or the Configuration page) | Object `{ "<profile id>/<transmission id>": <hertz> }`: replaces the verified frequency of one transmission, shown as an operator override. Integer 1000000 to 40000000000; at most 64 entries. An entry that matches no loaded profile or transmission is reported and not applied. Applies without a restart | no | yes |
| `processing.profileOverrides` | `{}` (every value from the selected profile) | `SATWEBRECEIVER_PROCESSING_PROFILE_OVERRIDES` | Object `{ "<parameter>": <value> }` in the file; `parameter=value` pairs separated by commas in the variable (which replaces the whole object of the file). Each parameter of the [profile catalog](../requirements/platforms.md#profile-catalog), each value an integer inside its hard limits (a power of two for `blockSizeSamples` and `fftMaxSize`) or `true`/`false` for `mergePipelineSegments`; a parameter at most once | yes | yes |

### SDR device entries

The key of an entry is the device identifier shown by the device manager: `<driver>:sn:<serial>`
for a unit with a unique serial (it keeps it on any USB port) or `<driver>:path:<connection path>`
otherwise (at most 256 bytes; letters, digits, `.`, `_`, `-` and `%` after the second `:`). Every option
of an entry is optional:

| Option | Default | Accepted values |
|---|---|---|
| `connectAtStartup` | `false` | `true` or `false`: connect the device when the application starts, once discovery lists it. A failure (busy, permission) is reported in the device state and not retried |
| `reconnect.enabled` | `true` | `true` or `false`: reconnect automatically after an unexpected disconnection |
| `reconnect.initialIntervalMs` | `1000` | Integer 100 to 600000: wait before the first attempt, doubled after each failed attempt |
| `reconnect.maxIntervalMs` | `30000` | Integer 100 to 600000, not below `initialIntervalMs`: longest wait between two attempts |
| `settings` | `null` | The last settings applied (below), re-applied when the device opens; `null` until the first one |
| `biasTee` | `false` | `true` or `false`: whether the Bias-T of the device is switched on when it connects and reconnects (on a unit that has one). Written only after the operator switched the Bias-T on or off. **Read the [safety note](../user-guide/sdr-configuration.md#bias-t-safety) before setting it to `true`** |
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

The default address is local only. The validation (and, as a second line, the server) refuses an address
that is not a loopback address unless `network.allowUnauthenticatedRemote` is `true`: the process then ends at startup
with exit code 3, a message on standard error and an entry in the `Security` log
([network-security.md](../security/network-security.md#listening-and-remote-access)).

**Remote access on a trusted network (until authentication exists).** Set `listenAddress` to the address
of the network interface (or `0.0.0.0`) and `allowUnauthenticatedRemote` to `true`. The system then runs
in the `Warning` state (`network.unauthenticated_remote`), the log says so, only clients inside
`allowedClientNetworks` are served (the others have the connection closed), and the server accepts
requests addressed by IP. To reach it by a name add the name to `allowedHosts`. Never forward the port to
the internet; the zero-risk alternative is an SSH tunnel
(`ssh -L 8790:127.0.0.1:8790 <host>`). Example:

```json
{ "network": { "listenAddress": "0.0.0.0", "allowUnauthenticatedRemote": true,
  "allowedClientNetworks": ["192.168.1.0/24"], "allowedHosts": ["receiver.local"] } }
```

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
- **Remote access:** a `network.listenAddress` that is not a loopback address needs
  `network.allowUnauthenticatedRemote` set to `true` (until authentication exists); the networks in
  `network.allowedClientNetworks` must then be valid CIDR entries, and an empty list is accepted with a
  warning because it serves nobody.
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
`SATWEBRECEIVER_` prefix that is not listed here is ignored with a warning.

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

## Errors

A malformed file, a newer schema version, an unknown key or an invalid value in the **file** does not
stop the startup: the file is preserved and replaced, and every problem (position, or key and rule) is
logged as a warning and kept in the recovery record ([recovery.md](recovery.md#invalid-configuration)).
A file that **cannot be read**, or an invalid **command-line or environment** value, stops the startup
with exit code 3 and a message naming the file, or the key, where the value came from and the accepted
values; nothing is changed. Exit codes: [app.md](../modules/app.md#exit-codes).
