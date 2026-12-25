# Remote access, HTTPS and reverse proxies

How to reach the station from another device and from outside your network without exposing it
carelessly. The rules the station applies are in
[network-security](../security/network-security.md); every option is in
[configuration](../operations/configuration.md#options). Task 124.

**Where you stand.** A new station listens on every interface (`0.0.0.0`, port 8790) and speaks plain
HTTP, so any device on your local network can open it. Until the first administrator exists the
station is open to everyone who can reach it: create the administrator first
([administration](administration.md)) and never expose a station without one to the internet. Plain HTTP
sends the password and the session cookie in clear: fine on a home network you trust, not on a network
shared with strangers and never over the internet.

| You want | Use | Station settings |
|---|---|---|
| Reach the station from your phone or computer at home | Nothing (plain HTTP), or HTTPS with a generated certificate | none, or `https: generated` |
| Use the phone sensors or location (a page needs a *secure context*: HTTPS, or `localhost`) | HTTPS | `https: generated` or a certificate of your own |
| Reach it from the internet | A VPN (best), or a reverse proxy with a certificate from a public authority | none (VPN), or `trustedProxies` + `allowedHosts` |
| Reach it from one other computer only, with nothing exposed | An SSH tunnel | `listenAddress: 127.0.0.1` |
| Only this computer | Loopback | `listenAddress: 127.0.0.1` |

## VPN

Put the station on a VPN (WireGuard or similar) and reach it by its private address. The station needs
no setting; the traffic is encrypted by the VPN. Add the address you use to the browser (an IP address is
accepted as the host name while the station listens on a non-loopback address) or a name to
`network.allowedHosts`. This is the option to prefer for access from the internet: nothing of the
station is exposed.

## SSH tunnel

On the station set `network.listenAddress` to `127.0.0.1`. From your computer:

```text
ssh -L 8790:127.0.0.1:8790 user@station
```

then open `http://localhost:8790`. Nothing but SSH is exposed. `localhost` is a secure context, so the
sensors work too.

## The compass of a phone

A station reached by plain HTTP from the network also answers by HTTPS on port `8791` (`network.phoneHttpsPort`, `0` turns it off). The code
of the antenna alignment leads the phone there. The phone shows a warning the first time, because the station made its own certificate:
continue only if the address is the one of your station. Open that port in the firewall of the station's computer if it has one.

## HTTPS from the station itself

Set `network.https` in the configuration file (or in the Configuration page, Network section; it applies
at the next start).

**Generated certificate** (the simplest):

```json
{ "network": { "https": "generated", "httpRedirectPort": 8080, "allowedHosts": ["receiver.local"] } }
```

At the first start the station creates its own certificate authority and a server certificate in
`<data directory>/tls/`, and writes the **fingerprints** in the log (`HTTPS certificate`). The
certificate covers `localhost`, the loopback addresses, the computer's host name and `<name>.local`,
its address on the local network and the names in `allowedHosts`. Add to `allowedHosts` any other name
or IPv4 address you will open the station by; the station then issues a new certificate under the same
authority, and the devices that trust the authority keep trusting it. With `httpRedirectPort` set,
`http://station:8080` sends the browser to `https://station:8790`.

The browser will warn about the certificate until the device trusts the authority:
[next section](#trusting-the-certificate-on-a-phone).

**Your own certificate** (from a public authority such as Let's Encrypt, or your organization):

```json
{ "network": { "https": "files",
               "certificateFile": "/etc/ssl/station/fullchain.pem",
               "privateKeyFile": "/etc/ssl/station/privkey.pem",
               "allowedHosts": ["station.example.org"] } }
```

Both paths are absolute, the files are PEM, the certificate chain starts with the server certificate.
Keep the key readable by the account that runs the station only. After the certificate is renewed,
restart the station. The station sends `Strict-Transport-Security` with this certificate.

If the files are missing or the key does not match the certificate the station **does not start**
(and says why in its log): it never falls back to plain HTTP.

## Trusting the certificate on a phone

A certificate the station generated is signed by the station's own authority, which a phone does not
know. A phone must trust that authority **once**; after that it opens the station without a warning, even
after the station issues a new certificate. This also makes the page a secure context, which the phone
sensors and geolocation need.

1. **Get the authority file** onto the phone. The safest way is to copy `authority.pem` from
   `<data directory>/tls/` by a channel you trust (a USB cable, a messaging app between your own
   devices, a file share) and give it the extension `.crt`. Or, from the phone, open
   `https://<station>:8790/api/v1/system/certificate/authority` in the browser, accept the warning for
   this one page, and save the `satwebreceiver-authority.crt` file it offers. A file downloaded over a
   connection the phone does not yet trust must be checked in step 2.
2. **Check the fingerprint.** Compare the SHA-256 fingerprint the phone shows for the file with the
   `authority` fingerprint in the station log (line `HTTPS certificate`) or in the `authorityFingerprintSha256`
   value of `https://<station>:8790/api/v1/system/certificate`. They must be identical. If they differ, do
   not install the file.
3. **Install it** as a trusted authority.
   - **Android:** Settings → Security (or Security and privacy) → Encryption and credentials → Install a
     certificate → *CA certificate*, accept the warning, choose the file. Chrome and the other browsers
     that use the system store trust it afterwards. (Firefox keeps its own store: import the file in its
     settings or enable its option to trust the system authorities.)
   - **iPhone and iPad:** open the file (Files, or the Safari download), allow the profile and install it
     from Settings → *Profile downloaded*; then Settings → General → About → *Certificate Trust Settings*
     and switch on full trust for *SatWebReceiver local authority*.
4. Open `https://<station>:8790`. The padlock appears. The names must be ones the certificate covers:
   an address or name you have not put in `allowedHosts` (or the station's own name or address) shows a
   name mismatch; add it and restart.

The menus change between versions of the phone software; the steps above name the settings, not their
position. Remove the authority from a phone that is no longer used: whoever can read its key (in the
data directory of the station) could issue certificates that phone accepts.

*Verified on a real phone: not yet. The steps are written from the platforms' documented behavior and are
pending a test on a phone (task 124).*

## Behind a reverse proxy

A reverse proxy terminates HTTPS and passes the requests to the station over plain HTTP. It can run on the
same computer (the station on `127.0.0.1`) or on another one (the station on a LAN address, with
authentication active). Three things must be right; if one is not, the sign-in answers `403
api.origin_not_allowed` or `421`.

1. **Tell the station which proxies to believe.** `network.trustedProxies` lists the addresses (or
   networks) the proxy connects from. Forwarding headers from any other address are ignored.
2. **Tell it the public name.** `network.allowedHosts` has the name people type, for example
   `station.example.org`.
3. **The proxy must send** the original `Host` (or `X-Forwarded-Host`), `X-Forwarded-For` (appended),
   `X-Forwarded-Proto` (`https`, overwritten, never copied from the client), and pass the WebSocket
   upgrade with a read timeout of at least 90 seconds.

Station on the same computer as the proxy:

```json
{ "network": { "listenAddress": "127.0.0.1",
               "allowedHosts": ["station.example.org"],
               "trustedProxies": ["127.0.0.1", "::1"] } }
```

Station on another computer (the proxy is at 192.168.1.10):

```json
{ "network": { "listenAddress": "0.0.0.0",
               "allowedHosts": ["station.example.org"],
               "trustedProxies": ["192.168.1.10"] } }
```

With the proxy, the station treats a request as HTTPS only because the trusted proxy says so, sets the
secure session cookie, sends `Strict-Transport-Security` and writes the real client address in its
Security log. The first administrator can be created at the station itself, or with the setup code of
the log from anywhere ([administration](administration.md)): with a same-host proxy the person at the
station is recognized only when the proxy forwards a loopback client address.

### Example: nginx

An example, not a requirement. Replace the names and the certificate paths. Not run against a real nginx
in task 124 (see below).

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 80;
    server_name station.example.org;
    return 301 https://$host$request_uri;
}

server {
    listen 443 ssl;
    server_name station.example.org;

    ssl_certificate     /etc/ssl/station/fullchain.pem;
    ssl_certificate_key /etc/ssl/station/privkey.pem;
    ssl_protocols       TLSv1.2 TLSv1.3;

    location / {
        proxy_pass http://127.0.0.1:8790;
        proxy_http_version 1.1;
        proxy_set_header Host              $host;
        proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-Host  $host;
        proxy_set_header Upgrade           $http_upgrade;
        proxy_set_header Connection        $connection_upgrade;
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
    }
}
```

`$proxy_add_x_forwarded_for` appends the client address to what the client sent, which is what the
station expects; `X-Forwarded-Proto` and `X-Forwarded-Host` are set, not appended.

### Example: HAProxy

An example, not a requirement. Replace the names and the certificate path (`station.pem` holds the
certificate chain followed by the key). Not run against a real HAProxy in task 124 (see below).

```haproxy
global
    log stdout format raw local0

defaults
    mode http
    log global
    timeout connect 5s
    timeout client  60s
    timeout server  60s
    timeout tunnel  1h

frontend http_in
    bind :80
    http-request redirect scheme https code 301

frontend https_in
    bind :443 ssl crt /etc/haproxy/certs/station.pem alpn http/1.1
    option forwardfor
    http-request set-header X-Forwarded-Proto https
    http-request set-header X-Forwarded-Host  %[req.hdr(Host)]
    default_backend station

backend station
    option httpchk
    http-check send meth GET uri /api/v1/system/info ver HTTP/1.1 hdr Host localhost
    server station 127.0.0.1:8790 check
```

`option forwardfor` adds the client address as an `X-Forwarded-For` line after any the client sent.
`timeout tunnel` is the idle timeout of the WebSocket after the upgrade. For a station on another
computer, replace `127.0.0.1:8790` with its address and add the proxy to `trustedProxies`.

The HAProxy PROXY protocol (`send-proxy`) is not supported by the station; use `option forwardfor`.

Programs that read the event stream of the external API (`/api/external/v1/events`, server-sent events)
need nothing more with the two examples: the station writes a comment every 20 s, which is inside both
timeouts, and asks nginx not to buffer the stream with `X-Accel-Buffering: no`. Do not enable response
compression for `text/event-stream`, and keep the idle timeout of the proxy over 20 s.

### What was tested

The behaviour the examples rely on (headers read from a trusted proxy and ignored from anyone else, the
`https` origin and the secure cookie behind a proxy that says `https`, the forwarded host, the client
address read from the right, the WebSocket handshake through a proxy) is covered by the automated tests
of `swr-api` (`tests/network.rs`, `src/route.rs`). The two configurations above were **not** run against
a real nginx and a real HAProxy: neither program was available where task 124 was done. Run them once
on your own setup and check the checklist below.

## Checklist after setting up

- `https://station.example.org` opens with a padlock, and sign-in works (no `403`).
- The Account or Administration page shows the sessions with your **real** address, not the proxy's.
- Live pages (spectrum, dashboard) keep updating: the WebSocket works through the proxy and does not
  close every minute.
- `http://` opens the HTTPS page (the redirect).
- The station is **not** reachable directly from the internet on its own port: only the proxy is.
- A first administrator exists.

## When something is wrong

| What you see | Likely cause |
|---|---|
| Sign-in answers `403 api.origin_not_allowed` behind a proxy | The proxy is not in `trustedProxies`, or it does not send `X-Forwarded-Proto: https`, or `allowedHosts` lacks the public name |
| `421 api.host_not_allowed` | The name in the address bar (or `X-Forwarded-Host`) is not in `allowedHosts` |
| The session cookie is not kept / you are signed out at once | The browser used HTTPS and the proxy did not say so (no `Secure` cookie name), or two proxies each add their own scheme |
| The Security log shows the proxy's address for every client | `X-Forwarded-For` is not sent, or the proxy is not in `trustedProxies` |
| The live pages reconnect every minute | The proxy closes an idle WebSocket: raise its read timeout above 90 seconds |
| The station will not start after you set `https` | The log names the file or the problem; the station does not fall back to HTTP |
| The browser says the certificate is for another name | Add the name or address to `allowedHosts` and restart; the certificate is issued again |
