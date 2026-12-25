# ADR-047 — How the phone reaches the station by HTTPS

- **Status:** Accepted, option 1 (2026-12-25, after the test on the owner's phone); the second port was built in task 444.
- **Date:** 2026-12-25
- **Related:** [ADR-032](ADR-032-native-https-and-trusted-proxies.md) (HTTPS, generated certificates, proxies),
  [ADR-046](ADR-046-simple-mode-as-its-own-application.md) (Simple mode), [network-security.md](../../security/network-security.md),
  [remote-access.md](../../user-guide/remote-access.md)

## Context

The browser gives a page the compass and the tilt of a phone only by HTTPS. A new station speaks plain HTTP, so today a beginner who
reads the code of the alignment gets the directions in words, without the compass. Nothing in the Simple mode turns HTTPS on. With
`network.https: generated` the compass is reachable, but the phone shows a warning first, because it does not know the authority of the station.

## What was measured (2026-12-25, Windows, Edge, debug build, `network.https: generated`, a name that is not `localhost`)

| Question | Result |
|---|---|
| Does the browser warn? | Yes, `ERR_CERT_AUTHORITY_INVALID`; the first screen offers only *Back* and *Advanced* |
| After going on, does the page have the sensors? | It is a secure context, and the orientation events, the share menu and the clipboard are there. The WebSocket opens |
| Is the warning repeated? | Not for a second page in the same browser profile |
| With the authority trusted (a client given only that file) | Accepted; refused at a name the certificate does not have |
| A new name in `allowedHosts` and a restart | New certificate, same authority: a device that trusted it still does |
| Behind a TLS proxy listed in `trustedProxies` | The station answers `https: off, secure: true`: it knows the connection is secure and has no certificate to explain |
| The alignment page of the phone with the WebSocket closed | Works: direction, height and signal are read by plain requests |

Edge on a computer has the engine of Chrome on Android, not its screens. **On the owner's phone (2026-12-25, model not recorded):** no reading of the sensors by plain HTTP, and the whole alignment by HTTPS after passing the warning.

## Options

| | 1. Explain the warning | 2. Authority of the station on the phone | 3. Public name and certificate | 4. Reverse proxy |
|---|---|---|---|---|
| Asked of a beginner | Two touches on the phone | A file and several settings screens | A name, an account at its provider, and a key of it in the station | A second program or computer, and three settings of the station |
| Android | Warning, *Advanced*, continue | *Install a certificate* in the settings, with its own warning; a screen lock is asked for ([Google][g]) | No warning | As its certificate: none with a public one |
| iPhone | Warning, *Show Details*, visit the website; the WebSocket may be refused afterwards ([Cockpit][c]) | Install the profile, then a second switch, *Certificate Trust Settings* ([Apple][a]) | No warning | As its certificate |
| How often | Again when the browser forgets; Chrome was reported to remember for one week ([study][w]) | Once per phone, ten years | Never | Never |
| Renewal | By the station, 825 days | By the station, same authority | Automatic or it stops: 64 days from February 2027, 45 from February 2028 ([Let's Encrypt][l]) | By the proxy |
| Without internet | Works | Works | Works only while the name resolves in the local network and the certificate is valid | As option 3 with a public name |
| Main risk | Teaches a person to pass a warning; the address is all they can compare | Whoever takes the key of the station can imitate any site for that phone | The address of the station in a public name; some routers refuse a public name that leads to a local address ([FRITZ!Box][f]) | Settings that must agree, or the sign-in is refused |

- For option 3 a station that the internet cannot reach has to prove the name by DNS ([DNS-01][d]). A short-lived certificate for an IP address
  does not help: it is for public addresses.
- Option 2 could be narrowed with name constraints in the authority; whether each phone respects them for an authority added by hand was not verified.

## Decision

**Option 1 for the beginner, and options 2 and 4 as they are today for who wants no warning.** Option 3 is not built into the station.

1. The Simple mode says, before the code is read, what the phone will show and what to touch, with the address to compare. **Built in task 444**; it is
   worth having under every option, and appears only when the station made its own certificate.
2. By plain HTTP the same place says that the phone works there without the compass. **Built in task 444.**
3. A **second port, only for HTTPS, for the phone** (`network.phoneHttpsPort`, default `8791`). The computer goes on at the plain address, with no
   warning, and the code leads the phone to the HTTPS one, with the generated certificate. Switching the only port to HTTPS instead would
   bring the warning to the computer too and break the addresses already saved. It is on by default;
   its rules are in [network-security.md](../../security/network-security.md#https-address-for-a-phone).
4. A station already reached by HTTPS through a proxy keeps the address of the page in the code; nothing is announced.

## Consequences

- One warning per phone and per week, more or less, explained beforehand; no account, no name, no service on the internet.
- On an iPhone that passed the warning, the alignment works without the WebSocket, but the other screens of the Simple mode may say that the
  station does not answer. The test on a real iPhone decides whether they also need a way without it.
- An attacker in the same network could show the same address with another certificate. The person who needs more uses option 2 or 4.

## Alternatives considered

- Automatic certificates in the station (ACME): refused by ADR-032; it would also need a name and a DNS key for each beginner.
- A name service of the project, one name per station: the smoothest for the beginner, but a service on the internet to keep running, out of scope.
- An application for the phone: another product, with its own stores and updates.

[g]: https://support.google.com/pixelphone/answer/2844832
[a]: https://support.apple.com/102390
[c]: https://cockpit-project.org/running/safari
[w]: https://research.google/pubs/a-week-to-remember-the-impact-of-browser-warning-storage-policies/
[l]: https://letsencrypt.org/2025/12/02/from-90-to-45.html
[d]: https://letsencrypt.org/docs/challenge-types/
[f]: https://en.fritz.com/service/knowledge-base/dok/FRITZ-Box-7590/3565_The-FRITZ-Box-reports-Your-DNS-rebind-protection-rejected-your-query-for-reasons-of-security
