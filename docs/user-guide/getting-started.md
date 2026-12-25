# Getting started

How to start SatWebReceiver and open its web interface. This page describes only what exists in this
version. When the interface opens for the first time it is in the [Simple mode](simple-mode.md), which guides you to the
first picture.

## Start the application

**Installed from a package**, the station is already running and starts with the computer:
[installation.md](../operations/installation.md). Go on with [opening the interface](#open-the-interface).

**From the project folder**, use the script of your computer:

| Computer | Command |
|---|---|
| Linux (including Raspberry Pi OS 64-bit) | `./run.sh` |
| Windows | `.\run.ps1` |

The script checks what is needed, asks before installing anything that is missing, builds the
application and starts it. Leave the window open while you use the station. On Linux, do not use `sudo`: the program
refuses to run as root.

## Open the interface

On the same computer, open a browser and go to:

```text
http://127.0.0.1:8790
```

The application listens on every network interface (`0.0.0.0`), so from another computer on the
local network open `http://<station address>:8790`. Until the first administrator exists the
interface is open to everyone who can reach the port: create the administrator before exposing the
station beyond the local network ([administration.md](administration.md#create-the-first-administrator): from this
computer no code is needed; from another one use the setup code the application prints in its log at start-up). To listen on this computer only, set `network.listenAddress` to
`127.0.0.1`.

If the port is already in use, the application stops with a message in the window; stop the other
program or change the port with `network.port` in the configuration file or the variable
`SATWEBRECEIVER_NETWORK_PORT` ([configuration](../operations/configuration.md)). It can also be
changed in the interface, in *Configuration*, and applies after a restart.

## First look

The first page is the [Simple mode](simple-mode.md). The rest of this section is about the Advanced mode, turned on in its *Settings*.

- The **menu** on the left lists the modules in groups. The current page is highlighted. On a narrow
  screen the menu opens with the button at the top left.
- The **top bar** shows where you are and, on the right, the **connection** to the application:
  `Connected`, `Reconnecting` or `Disconnected`.
- The menu has a **language** selector (English or Brazilian Portuguese) and a **light or dark theme**
  button. Both choices are remembered by the browser.
- Its first page is the **Dashboard**: [dashboard.md](dashboard.md).

## Use on a phone

The whole interface works on a phone: the menu opens with the button at the top left, controls are large
enough for a finger, and the image viewer answers to touch.

- **Reach it.** On the same network, open `http://<station address>:8790`. Create the administrator first
  ([administration.md](administration.md#create-the-first-administrator)). From outside, see
  [remote-access.md](remote-access.md).
- **Viewer gestures.** With the whole image in view, swipe left or right to go to the next or previous
  image of the list; double-tap to zoom to 100 % on the spot you touched, and double-tap again to go
  back; pinch with two fingers to zoom and drag to move a zoomed image. A vertical swipe scrolls the
  page. The image animation (Image Animation) also answers to swipes.
- **Gallery filters.** On a narrow phone the filters are behind the **Filters** button, which opens a
  window; the chosen filters stay visible as chips.
- **Install to the home screen.** The interface has a web app manifest and icons, so it can open in its
  own window like an application. Browsers offer this only for `https://` or `http://localhost`; over a
  plain `http://` address on a local network the page opens normally but can only be bookmarked.
  - **Android, Chrome:** open the menu (three dots), choose **Install app** (or **Add to Home screen**),
    and confirm.
  - **iPhone or iPad, Safari:** tap **Share**, then **Add to Home Screen**, and confirm.
  - **Desktop, Chrome or Edge:** use the install icon in the address bar, or the browser menu entry
    **Install SatWebReceiver**.
- **Online only.** The installed application shows live data and nothing is stored for offline use: it
  needs the server to be reachable, like the browser tab.

## Stop the application

Press `Ctrl+C` in the window where it runs. The application stops its parts in order and exits. The
browser then shows `Reconnecting` and later `Disconnected` until the application is started again.

## Where the data is kept

Settings, logs and, in later versions, recordings and images are kept in the data directory: a folder
named `data` next to where the application was started, unless the configuration says otherwise.
