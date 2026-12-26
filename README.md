<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="branding/svg/logo-on-dark.svg">
  <img src="branding/svg/logo-on-light.svg" width="260" alt="SatWebReceiver">
</picture>

# SatWebReceiver

### Your own weather-satellite ground station, run entirely from a web browser.

Plug in an SDR, point a dish, and watch the Earth arrive — from a PC, a Raspberry Pi or your phone.

**One application** · **Rust + React** · **Linux ARM64 / x86_64 and Windows** · **GPL-3.0-or-later**

[**Download**](https://github.com/jmceara/satwebreceiver/releases) · [Screenshots](docs/SCREENSHOTS.md) · [Quick start](#quick-start) · [User guide](docs/user-guide/INDEX.md) · [Credits](#thanks-and-credits)

<img src="docs/images/screenshots/desktop/simple-home.jpg" width="860" alt="Full-disk colour picture of the Earth received by the station">

</div>

> **Status: pre-release (0.1).** GOES-R HRIT works end to end. The project has not reached version 1.0: see
> the [release notes](docs/releases/0.1.0.md) for the known limitations and the [roadmap](#roadmap).
>
> The screenshots come from a real station — a Raspberry Pi 4 with an Airspy Mini and a 0.7 m dish receiving
> GOES-19. Location and network details are masked.

## Why SatWebReceiver

**📡 One application, start to finish.** Demodulation, error correction, file reassembly, image products,
colour composites, gallery, animations, text search and monitoring. No chain of separate programs and no
configuration files to edit by hand.

**🧭 It helps you aim the antenna.** Your phone's compass, tilt sensors and GPS do the coarse aim; the live
signal does the fine adjustment.

**🙂 Two interfaces in one.** A **Simple** mode with three screens for someone who just wants the pictures,
and an **Advanced** mode with everything.

**📱 Made for the phone too.** Every screen adapts to a small display.

**🔒 Safe to leave running.** Accounts, roles, sessions, rate limits, optional HTTPS, backups and retention
policies. Reception never waits for the interface or the disk.

## A dashboard in four styles

Choose the one that suits you, light or dark, and edit its widgets.

| Widgets and story | Clean analytics |
|:---:|:---:|
| <img src="docs/images/screenshots/desktop/dashboard-story.jpg" width="420" alt="Widgets and story dashboard"> | <img src="docs/images/screenshots/desktop/dashboard-analytics.jpg" width="420" alt="Clean analytics dashboard"> |
| **Mission control** | **Signal chain** |
| <img src="docs/images/screenshots/desktop/dashboard-mission-dark.jpg" width="420" alt="Mission control dashboard"> | <img src="docs/images/screenshots/desktop/dashboard-chain-dark.jpg" width="420" alt="Signal chain dashboard"> |

## From radio signal to picture

| Live spectrum and waterfall | Image viewer |
|:---:|:---:|
| <img src="docs/images/screenshots/desktop/spectrum-waterfall.jpg" width="420" alt="Spectrum analyzer and waterfall"> | <img src="docs/images/screenshots/desktop/image-viewer.jpg" width="420" alt="Image viewer"> |
| **False colour** | **Side-by-side comparison** |
| <img src="docs/images/screenshots/desktop/image-viewer-false-colour.jpg" width="420" alt="False colour full disk"> | <img src="docs/images/screenshots/desktop/image-comparison.jpg" width="420" alt="Image comparison"> |

- **GOES-R HRIT/EMWIN** (GOES-16/18/19): images, NWS charts, EMWIN bulletins and DCS messages, including the
  Himawari-9 full disks relayed by GOES-18.
- **Automatic enhanced products**: false colour, GeoColor-style composites, infrared and water-vapour tables,
  Level 2 products and map overlays, made as the images arrive.
- **Latest images, gallery, zoom viewer, comparison, animations and export**, plus an optional **public
  gallery** for visitors without an account, with your watermark.
- **Search the received text** with composite filters and export the results.
- **Receivers:** Airspy family, RTL-SDR (Blog V3 tested), optional SoapySDR, and remote receivers over
  `rtl_tcp` and Airspy SpyServer, with guarded Bias-T control and IQ recording and playback.

## Point the dish with your phone

| Where to point | On the dish |
|:---:|:---:|
| <img src="docs/images/screenshots/desktop/antenna-pointing.jpg" width="560" alt="Azimuth, elevation and skew"> | <img src="docs/images/screenshots/mobile/simple-antenna-phone.jpg" width="200" alt="Phone resting on the antenna arm"> |

True and magnetic azimuth, elevation and feed skew for your location; pass prediction for orbiting
satellites; phone-sensor coarse aim; a live signal page with a one-handed field mode, tone and vibration; a
guided assistant and an alignment log. Phone sensors need HTTPS, and the station can make its own
certificate. A metal dish disturbs a phone's compass, so treat it as an aid for the first aim.
Details: [antenna alignment guide](docs/user-guide/antenna-alignment.md).

## Simple on a phone

<p align="center">
<img src="docs/images/screenshots/mobile/first-run.jpg" width="200" alt="First run">
<img src="docs/images/screenshots/mobile/simple-home.jpg" width="200" alt="Latest picture">
<img src="docs/images/screenshots/mobile/simple-storms.jpg" width="200" alt="Storm clouds">
<img src="docs/images/screenshots/mobile/simple-animation.jpg" width="200" alt="The day in motion">
<img src="docs/images/screenshots/mobile/simple-antenna.jpg" width="200" alt="Signal quality">
<img src="docs/images/screenshots/mobile/simple-settings.jpg" width="200" alt="Settings">
</p>

In the Simple mode one tap chooses the kind of picture (colour, clouds, moisture, storms, ground
temperature, cloud height) and another plays it in motion over today, yesterday or everything stored, with
the time written on each frame of an exported animation.

📷 **[See the full screenshot gallery →](docs/SCREENSHOTS.md)** (desktop and phone, Simple and Advanced modes)

## Satellites

| Reception | State |
|---|---|
| GOES-R HRIT / EMWIN | Working, received on real hardware |
| Meteor-M LRPT | Experimental: tested on a recording only, no live pass received ([guide](docs/user-guide/meteor-lrpt.md)) |
| HimawariCast | Experimental: never received from the real signal ([guide](docs/user-guide/himawaricast.md)) |

Compatibility is declared only for what was tested: see [compatibility](docs/operations/compatibility.md).

## Download

Packages of each version are on the [releases page](https://github.com/jmceara/satwebreceiver/releases).

| Your computer | File |
|---|---|
| Raspberry Pi 3 or 4, 64-bit Raspberry Pi OS | `satwebreceiver_<version>_arm64.deb` |
| Linux x86_64 (Debian 11+, Ubuntu 22.04+) | `satwebreceiver_<version>_amd64.deb` |
| Windows 10 or 11, 64-bit | `satwebreceiver-<version>-windows-x86_64.msi` |

Portable archives and `SHA256SUMS` are there too; check your download with it. The files are not signed yet,
so Windows may warn about an unknown publisher. See [installation](docs/operations/installation.md).

## Quick start

To build from the source instead:


| Tool | Version |
|---|---|
| Rust (via [rustup](https://rustup.rs)) | stable, **1.95 or newer** |
| Node.js | **24.15 or newer** |
| C toolchain | Linux: `build-essential pkg-config`; Windows: Visual Studio 2022 Build Tools with *Desktop development with C++* |
| SDR libraries *(only for the matching driver)* | `libairspy`, `librtlsdr` (RTL-SDR Blog build recommended), `SoapySDR` |

The run scripts check every dependency, **ask before installing anything**, build, and start the station.

```bash
git clone https://github.com/jmceara/satwebreceiver.git
cd satwebreceiver
./run.sh            # Linux x86_64 / ARM64 (Raspberry Pi OS 64-bit, Debian, Ubuntu)
```

```powershell
.\run.ps1           # Windows x86_64
```

Then open **http://127.0.0.1:8790**. To reach the station from another computer or a phone, see
[remote access](docs/user-guide/remote-access.md). `check`, `build --release`, `test` and `help` work on both
scripts.

Manual build:

```bash
cd frontend && npm ci && npm run build && cd ..
cargo build --release --features driver-airspy,driver-rtlsdr
```

A Raspberry Pi 3 is slow and short of memory for compiling; build on a faster machine or cross-build (see
[setup](docs/development/setup.md)).

**Platforms** (64-bit only): Windows x86_64, Linux x86_64 and Linux ARM64 (Raspberry Pi 3 and 4; the Pi 5 is
expected to run the same build but is not tested). Validation on every platform is still in progress.

**To receive GOES HRIT** you need an Airspy Mini/R2 or an RTL-SDR Blog V3, a dish with a feed for
1694.1 MHz, a low-noise amplifier and filter, and a clear view of the satellite. Start with
[getting started](docs/user-guide/getting-started.md).

## Documentation

[All documentation](docs/INDEX.md) · [User guide](docs/user-guide/INDEX.md) ·
[Releases](docs/releases/INDEX.md) · [Architecture](docs/architecture/INDEX.md) · [Hardware tested](docs/hardware/INDEX.md) ·
[Protocols](docs/protocols/INDEX.md) · [Security](docs/security/baseline.md)

## Roadmap

Planned for 1.0: more security hardening, long-duration tests, validation and performance tuning on every
supported platform, signed installers, real-phone validation of the alignment tools.

After 1.0: more satellites and protocols (NOAA APT and HRPT, GOES GRB and GVAR, GK-2A and others), rotator
control and automatic tracking, map reprojection, a public API and multi-station management. The full plan is
in the [roadmap](docs/development/roadmap.md). Plans change; nothing here is a promise or a date.

## Thanks and credits

SatWebReceiver stands on the work of people who opened the way. Thank you.

- **[goestools](https://github.com/pietern/goestools)** by **Pieter Noordhuis** — our main reference for how
  to receive and process GOES HRIT, and the source of colour gradients and lookup behaviour (BSD-2-Clause).
- **[USRadioGuy](https://usradioguy.com)** (**Carl Reinemann**) — a great deal of the knowledge and data used
  here, **including colour palettes**: false-colour tables and curves, enhancement gradients, sample
  configurations and the [USRadioguy edition of goestools](https://github.com/creinemann/goestools).
- **Harry Dove-Robinson** — the [wx-star.com false-colour tables](https://github.com/hdoverobinson/wx-star_false-color).
- **Taylor Bates** and Carl Reinemann — the Level 2 product gradients.
- The **[SatDump](https://github.com/SatDump/SatDump)** contributors and the authors of the
  **matplotlib** colour maps.
- The SDR and weather-satellite community, and the Rust, Tokio, Axum, SQLite, React and Vite projects.

Exact sources, authors and licences of every third-party item are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

**SatWebReceiver is an independent project.** It is not affiliated with, sponsored by or endorsed by
goestools, USRadioGuy, wx-star.com, SatDump, NOAA, JMA, EUMETSAT, the makers of any receiver, or any other
project or organization named here. Their names belong to their owners, and mistakes in this software are
ours, not theirs.

## Support the project

SatWebReceiver is free software developed in spare time. If it is useful to you, please consider a donation.

<!-- TODO(owner): add the donation links (GitHub Sponsors, Ko-fi, PIX, ...). -->
*Donation options will be listed here soon.*

## Disclaimer — AI-developed software, use at your own risk

**This software was designed and written with the help of artificial intelligence (AI) coding assistants,
under the direction of its author.** It has been tested, but it has not been audited by independent engineers
or security professionals, and it has only been exercised on a limited set of hardware and platforms.

- It is provided **"as is", without warranty of any kind**, express or implied (GPL-3.0 sections 15 and 16,
  [LICENSE](LICENSE)).
- **You use it entirely at your own risk.** The author and contributors accept **no responsibility or
  liability** for any damage, data loss, hardware damage, interference, injury or other consequence of
  building, installing or operating it.
- **Hardware safety is yours to verify.** A receiver's *Bias-T* puts DC on the cable and can damage equipment
  that cannot take it. Mounting and aiming a dish carry physical risks.
- **Do not expose a station to the internet without understanding the implications**
  ([remote access](docs/user-guide/remote-access.md)).
- Not for safety-critical or operational forecasting use; follow your national meteorological service for
  warnings.
- You are responsible for the radio-reception, data-use and licensing rules of your country and of each data
  source.

## Contributing and license

Issues and pull requests are welcome at <https://github.com/jmceara/satwebreceiver>. Run `./run.sh test` (or
`.\run.ps1 test`) before sending a change, add tests with new features and read the
[development standards](docs/development/standards.md).

SatWebReceiver is free software under the **GNU GPL, version 3 or later** ([LICENSE](LICENSE)); contributions
are accepted under the same license. Weather data and imagery belong to their respective operators (NOAA,
JMA, EUMETSAT, ...); check their terms before redistributing.
