# Threat model

Assets, trust boundaries and threats of SatWebReceiver, with the controls of the
[baseline](baseline.md) that answer them. Method: threats per boundary (STRIDE categories in
brackets). Reviewed when a boundary, an asset or a control changes.

## Assets

| Asset | Why it matters |
|---|---|
| A1 Host | The service runs on the operator's machine (often a Raspberry Pi on a home network) |
| A2 Reception continuity | Unattended reception is the purpose of the system; a pass lost is lost forever |
| A3 Received products | Images and files; originals are never recoverable once lost |
| A4 Credentials and sessions | Password hashes, session tokens, API tokens, setup token, TLS private key |
| A5 Configuration | Controls frequencies, devices, network exposure and storage paths |
| A6 SDR hardware | Bias-T can power an LNA; wrong settings can damage equipment |
| A7 Disk space | Shared with the host; exhaustion affects the whole machine |

## Trust boundaries

| ID | Boundary | Who is on the other side |
|---|---|---|
| B1 | Local network → HTTP/WebSocket server | Any device on the LAN, and any web page open in a browser on the LAN (CSRF, DNS rebinding) |
| B2 | External network → server | Internet, when the operator enables remote access (directly, by proxy or by VPN) |
| B3 | Signal received over the air → demodulator, decoders, parsers | Anyone with a transmitter; corrupted or crafted frames |
| B4 | Files uploaded by the operator → server | Backup files and IQ recordings of unknown origin |
| B5 | USB device → driver | The SDR firmware, or a malicious USB device; also other local processes competing for the device |
| B6 | Station → export folder or webhook receiver ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md)) | Shared folders read by other programs and people; services on the internet or, when allowed, on the local network |
| B7 | Program of a third party → external API ([ADR-041](../architecture/decisions/ADR-041-public-api.md), from task 362) | Software the operator does not control, holding a token; whoever reads its files, its traffic or its repository |

Inside the boundary: the process, its data directory and the host administrator. A compromised
host administrator is out of scope.

## Threats and controls

| ID | Boundary | Threat [category] | Controls |
|---|---|---|---|
| T1 | B1 | Unauthenticated use of the API from the LAN [Spoofing, Elevation] | NET-1, NET-2, NET-8, API-2, NET-7 |
| T2 | B1 | A web page in the operator's browser sends requests to the local server (CSRF) [Tampering] | NET-4, API-6, AUTH-3 |
| T3 | B1 | DNS rebinding reaches the loopback server through the browser [Spoofing] | NET-3, NET-4 |
| T4 | B1, B2 | Interface framed, script injection or content sniffing [Tampering] | NET-5, API-1, API-5 |
| T5 | B1, B2 | Password guessing [Spoofing] | API-4, AUTH-1, AUTH-6 |
| T6 | B1, B2 | Session theft or reuse [Spoofing] | AUTH-3, NET-6, OPS-4 |
| T7 | B2 | Credentials and data read in transit [Information disclosure] | NET-6, NET-2 |
| T8 | B1, B2 | Request or connection flood starves acquisition [Denial of service] | API-3, API-4, WS-2, WS-3, OPS-3 |
| T9 | B1, B2 | Malformed or oversized REST/WebSocket input [Tampering, DoS] | API-1, API-3, WS-1, WS-3 |
| T10 | B1, B2 | Takeover during first access, before an administrator exists [Elevation] | AUTH-4, NET-2 |
| T11 | B1, B2 | An authenticated low-privilege user changes devices, network or users [Elevation] | API-2, AUTH-5, AUTH-6 |
| T12 | B1, B2 | Internal details leaked in errors or logs [Information disclosure] | API-5, OPS-4 |
| T13 | B3 | Crafted frame or packet causes a crash, hang or memory exhaustion in a parser [DoS, Elevation] | FILE-4, OPS-3 |
| T14 | B3 | Crafted LRIT/HRIT header names a path outside the products directory [Tampering] | FILE-1, FILE-4 |
| T15 | B3 | Signal flood (strong carrier, continuous valid frames) fills the disk [DoS] | OPS-3, OPS-6 |
| T16 | B4 | Malicious backup overwrites configuration, credentials or files outside the data directory [Tampering, Elevation] | FILE-1, FILE-3, OPS-5; task 030: the validation chain of [backup.md](../operations/backup.md#validation-chain), files written only in the staging directory under names chosen by the code, the credential store never part of a backup |
| T17 | B4 | Oversized or malformed IQ upload exhausts memory or disk [DoS] | FILE-3, API-3, OPS-3 |
| T18 | B4, B1 | Paths or names from an upload or request used in a shell command [Elevation] | FILE-2, FILE-1 |
| T19 | B5 | Device returns malformed data or sizes to the driver [Tampering, DoS] | FILE-4, OPS-3 |
| T20 | B5 | Running as root to reach the USB device exposes the whole host [Elevation] | OPS-1 |
| T21 | B5 | Another process or a second session opens the same SDR [DoS] | OPS-1 (device rule limited to the service group); centralized device management ([../requirements/sdr-hal.md](../requirements/sdr-hal.md)) |
| T22 | — (inside) | Local users of the host read credentials or configuration [Information disclosure] | AUTH-2, OPS-2 |
| T23 | — (supply chain) | Vulnerable or malicious dependency [Tampering] | DEP-1, DEP-2 |
| T24 | B1, B2 | Bias-T or gain enabled remotely on an incompatible setup damages equipment [Tampering] | API-2 (operator role), API-1 (capability check, [sdr-hal](../requirements/sdr-hal.md#bias-t)), HW-1 (off by default, explicit decision, audited) |
| T25 | B1, B2 | Reference or recording file silently replaced, corrupting regression results [Tampering] | FILE-5 |
| T26 | B1, B2 | Repudiation of administrative changes [Repudiation] | AUTH-6 |
| T27 | B1, B2 | A client forges forwarding headers (client address, scheme, host) to evade throttling and log attribution, to pass as local at first access or to flip the `Origin` scheme rule [Spoofing, Elevation] | NET-10, NET-3, NET-4, AUTH-4 |
| T28 | B1 | A device is made to trust a certificate authority an attacker supplied instead of the station's (the authority is downloaded over a connection that is not yet trusted) [Spoofing, Information disclosure] | NET-6 (fingerprint in the log and on the certificate resource, compared by the person; [how a phone trusts it](../user-guide/remote-access.md#trusting-the-certificate-on-a-phone)) |
| T29 | B6, B1 | A webhook is used to reach the station itself, the local network or a cloud metadata address (SSRF, DNS rebinding, redirect) [Elevation, Information disclosure] | NET-9, NET-4, API-2 |
| T30 | B6 | A secret or station data leaves through a hook or an exported file: a hook pointed at another server, the location derived from pass times, a serial number [Information disclosure] | NET-9 (origin of the secret), AUTH-2, OPS-4, OPS-7, HW-2 |
| T31 | B6, B1 | An export rule writes outside the intended folder, over existing files or through a link [Tampering] | FILE-6, FILE-1, API-2 |
| T32 | B3, B6 | Data from the air reaches a file name, an extension, a spreadsheet cell, a program argument or an environment variable and is executed by another program [Tampering, Elevation] | FILE-6, FILE-4, FILE-2 |
| T33 | B1, B2, B4 | A stolen administrator session, or a restored backup, makes the station run a program, or send or write data somewhere new [Elevation] | FILE-2, API-2, FILE-3, FILE-6, OPS-8 (master switches and roots stay the station's on a restore) |
| T34 | B6, B3 | A slow or dead destination, a hanging command or a flood of products starves reception or fills a disk [Denial of service] | OPS-8, OPS-3 |
| T35 | B7, B1, B2 | An API token is stolen from a program, a repository or plain HTTP and used by someone else [Spoofing, Information disclosure] | AUTH-7, AUTH-8, NET-6 |
| T36 | B7 | A token can do more than it needs, or more than its owner may do now, or reaches the internal API [Elevation] | AUTH-8, API-7, API-2 |
| T37 | B7, B1, B2 | Tokens are guessed, or the answers tell which tokens or resources exist [Spoofing, Information disclosure] | AUTH-7, API-8, API-5 |
| T38 | B7 | A client polls, downloads or holds streams until reception starves, or uses up the allowance of a shared address [Denial of service] | API-8, API-4, OPS-3 |
| T39 | B7 | A token ends up in an address, a log, a diagnostic bundle or an error [Information disclosure] | AUTH-7, OPS-4, API-5 |
| T40 | B7 | The public contract reveals the station: location, serial numbers, client addresses, or an internal field added later [Information disclosure] | API-7, OPS-7, HW-2 |
| T41 | B1, B2 | A stolen administrator session creates a token that outlives it [Elevation, Repudiation] | AUTH-7, AUTH-3, AUTH-6 |
| T42 | B4, B1 | The logo of the watermark is a crafted, oversized or active file [Tampering, DoS] | FILE-3 (raster only, 2 MiB and 2048 pixels a side checked before decoding, written again without metadata, name made from the content), API-2 |
| T43 | B1 | With the watermark on, a public route gives the unmarked original, or the text of the mark reveals the station [Information disclosure] | API-7, OPS-7; [ADR-043](../architecture/decisions/ADR-043-watermark.md): only the marked file or `404` (enforced by task 397 through one gate, tested on every public route, after cache deletion and during the back-fill), an allow-list of fields without position, reception or identifiers |

## Cross-review

Every threat above has at least one control, and every control of the baseline answers at least one
threat. A change to either table keeps both properties; the task that changes them records the
check in its execution log.

## Accepted risks

- Milestones M1–M3, with `network.allowUnauthenticatedRemote` on
  ([ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md)): any host on the
  allowed networks had full unauthenticated access (T1, T24). Ended by task 116: the option was
  removed and a non-loopback address now needs authentication active.
- A user with administrator role is trusted with the host configuration of the service.
- Radio jamming of the downlink is out of scope; the system reports signal loss, it cannot prevent
  it.
- Plain HTTP on a LAN is the default ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md)):
  credentials and the session cookie cross the LAN in clear until the operator turns on native HTTPS or puts
  a reverse proxy in front ([network-security](network-security.md#listening-and-remote-access)). Never
  reach the station from the internet this way.
- The generated certificate is trusted by the person who installs its authority on a device; the
  authority private key sits in the data directory, readable by the account of the station and
  Administrators/root only. Anyone who can read that key can issue certificates the devices that trust
  the authority accept for any name: protect the data directory, and remove the authority from a device
  that is no longer used.
- A webhook with `allowPrivate`, or with an `http://` address, trusts that network: the message and the secret travel in clear
  ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 6).
- `images.animationFfmpegPath` lets an administrator name, also through a restored backup, a program the station runs with fixed
  arguments (T33). Command hooks were refused by the owner on 2026-12-23 ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 8); **this path is still not accepted:** question (b) of that decision is with the owner.
- Who holds a token with `receptions:read`, `products:read` or the events of a polar satellite can estimate roughly where the station is from the
  times and public orbital elements (T40). **For the owner's review** ([ADR-041](../architecture/decisions/ADR-041-public-api.md), point 5).
- A token sent over plain HTTP crosses the network in clear, as the session cookie does (T35); the creation screen says so.
