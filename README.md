# SatWebReceiver

A weather-satellite ground station you operate entirely from a web browser. Plug in an SDR receiver,
point a dish, and SatWebReceiver receives, decodes, stores and displays the images and data — and,
unusually, helps you **aim the antenna using your phone's sensors and the live signal**.

> **Status: pre-release (0.1).** The first complete pipeline (GOES-R HRIT) works end to end, but no
> installer is published yet and the project has not reached version 1.0. See the
> [roadmap](#roadmap).

## Support the project

SatWebReceiver is free software developed in spare time. If it is useful to you and you would like to
help keep it going, please consider a donation.

<!-- TODO(owner): replace the line below with the donation links (GitHub Sponsors, Ko-fi, PIX, ...), e.g.
     - [GitHub Sponsors](https://github.com/sponsors/jmceara)
     - [Ko-fi](https://ko-fi.com/...) -->
*Donation options will be listed here soon.*

## Disclaimer — AI-developed software, use at your own risk

**This software was designed and written with the help of artificial intelligence (AI) coding
assistants, under the direction of its author.** It has been tested, but it has not been audited by
independent engineers or security professionals, and it has only been exercised on a limited set of
hardware and platforms.

- It is provided **"as is", without warranty of any kind**, express or implied, including merchantability,
  fitness for a particular purpose and non-infringement (see the GPL-3.0 sections 15 and 16 in
  [LICENSE](LICENSE)).
- **You use it entirely at your own risk.** The author and contributors accept **no responsibility or
  liability** for any damage, data loss, hardware damage, interference, injury or any other consequence
  of building, installing or operating it.
- **Hardware safety is yours to verify.** Some receivers can power an antenna amplifier through the cable
  (*Bias-T*); enabling it on a cable or device that cannot take DC power can damage equipment. Climbing,
  mounting and aiming a dish also carry physical risks.
- **Do not expose a station to the internet without understanding the security implications**, and
  follow the guidance in the [remote access guide](docs/user-guide/remote-access.md).
- Not for safety-critical, life-critical or operational forecasting use. Received images are
  informational; follow your national meteorological service for official warnings.
- You are responsible for complying with the radio-reception, data-use and licensing rules that apply in
  your country and to each data source.

## Screenshots

<!-- TODO(owner): save the images in docs/images/ and replace the line below with a table such as:
     | <img src="docs/images/dashboard.png" width="400"><br>**Dashboard** | <img src="docs/images/spectrum-waterfall.png" width="400"><br>**Spectrum and waterfall** |
     Suggested files: dashboard, spectrum-waterfall, alignment-phone, alignment-field-mode, gallery,
     false-colour (.png). -->
*Screenshots will be added here.*

## Highlights

### Antenna alignment and pointing — with your phone as the aiming instrument

Pointing a dish at a geostationary satellite is the hardest part of a station, so the interface has a
whole **Antenna Alignment** area built around it:

- **Station and antenna registration.** Enter or detect your location (decimal degrees or DMS, altitude,
  time zone) and describe the dish (type, size, feed, polarization, front end). The beamwidth is
  estimated and labelled as an estimate.
- **Pointing angles.** True azimuth, **magnetic azimuth** (using the NOAA World Magnetic Model for your
  location and date, or a declination you enter), elevation, distance, visibility, feed **skew**, an
  elevation mask and optional atmospheric refraction, shown on a compass and an elevation gauge.
- **Orbital data and passes.** TLE/OMM elements with an age warning (fetching from the network is off by
  default; you can upload a file instead), SGP4 position, and **pass prediction** with sky plots, a
  horizon mask for trees and buildings, and expected Doppler shift for non-geostationary satellites.
- **Phone coarse alignment.** Open the page on your phone and rest it on the dish: it uses the phone's
  **GPS, compass (magnetometer) and tilt sensors** to show *Turn right 12°*, *Raise*, *ON TARGET*, with
  a tolerance based on your dish's beamwidth, plus compass calibration and a mounting guide.
- **Signal-based fine alignment.** The **Signal** page and a one-handed **Field mode** for the phone
  show a live signal-quality score, SNR trend and best value, the decoder's Viterbi-per-frame figure
  (the number Goestools users know), optional **tone and vibration feedback**, and **live gain, AGC and
  Bias-T control** while you turn the dish.
- **Alignment assistant and log.** An eight-step guided workflow (satellite → location → angles →
  signal → record positions → compare → best alignment) that resumes on another device, and a log that
  records azimuth, elevation, skew and the readings of each attempt so you can compare positions.

Phone sensors require the page to be served over **HTTPS** (a browser rule); the station can generate a
certificate for you. Details: [Antenna Alignment guide](docs/user-guide/antenna-alignment.md) and
[Remote access](docs/user-guide/remote-access.md). The metal of a dish disturbs a phone's magnetometer, so
the compass is an aid for the first coarse aim and the signal gives the fine adjustment.

### Reception

- **GOES-R HRIT** (GOES-16/18/19) — demodulation, error correction, LRIT/HRIT reconstruction, images and
  EMWIN text products, comparable to the `goesrecv` / `goeslrit` / `goesproc` chain of
  [goestools](https://github.com/pietern/goestools), in a single application.
- **Receivers:** Airspy family, RTL-SDR (RTL-SDR Blog V3 tested), optional SoapySDR, and **remote
  receivers** over `rtl_tcp` and Airspy SpyServer. Bias-T management with safety confirmations. Hardware
  test records: [docs/hardware](docs/hardware/INDEX.md).
- **Spectrum analyzer and waterfall** in the browser, with IQ recording and playback.
- Designed so reception is never disturbed by the interface, storage or downstream processing.

### Images and products

- Image gallery, viewer with zoom, product catalog, latest-images overview, animations and export.
- **Image enhancement**: adjustments, CLAHE, LUTs, RGB composites and **automatic false-colour products**
  in the style of goestools, with geostationary navigation, map overlays and pixel-level physical values.
- **Public gallery**: optionally share chosen images on a page visitors open without an account.
- Retention policies, reception history and reception-quality charts.

### Operation

- Browser-only management: dashboard, SDR manager, pipelines, plugins, satellites, logs, system
  monitor, configuration editors (a *simple* and an *advanced* mode), backup and administration.
- Authentication, roles, sessions, rate limiting, optional HTTPS, and a documented
  [security baseline](docs/security/baseline.md).
- English interface with Brazilian Portuguese available.
- Platforms (64-bit only): Windows x86_64 (the main development platform), Linux x86_64 and Linux ARM64
  (Raspberry Pi 3/4/5; the Raspberry Pi 5 is expected to run the same 64-bit ARM build but is not tested). Full validation on every platform is still pending (see the roadmap).

## Building and running

### Requirements

| Tool | Version |
|---|---|
| Rust (via [rustup](https://rustup.rs)) | stable, **1.95 or newer** (`rust-toolchain.toml` pins the channel) |
| Node.js | **24.15 or newer** (npm included) — builds the web interface |
| C toolchain | Linux: `build-essential pkg-config`; Windows: Visual Studio 2022 Build Tools with *Desktop development with C++* |
| SDR libraries *(optional, only for the matching driver)* | `libairspy`, `librtlsdr` (RTL-SDR Blog build recommended), `SoapySDR` |

You do not have to install these by hand: the run scripts check every dependency, **ask before installing
anything that is missing**, build, and start the station.

### Quick start

```bash
git clone https://github.com/jmceara/satwebreceiver.git
cd satwebreceiver

./run.sh            # Linux x86_64 / ARM64 (Raspberry Pi OS 64-bit, Debian, Ubuntu)
```

```powershell
.\run.ps1           # Windows x86_64
```

Then open **http://127.0.0.1:8790** in a browser. On first start, create the first administrator from the
station itself (or with the setup code printed in the log). To reach the station from another computer or a
phone, see [Remote access](docs/user-guide/remote-access.md).

Useful commands (same on both scripts):

```bash
./run.sh check            # verify dependencies only; installs nothing
./run.sh build --release  # optimized build
./run.sh test             # the same checks as CI
./run.sh help
```

### Manual build

```bash
cd frontend && npm ci && npm run build && cd ..   # the web interface
cargo build --release                             # the station (binary: satwebreceiver)
cargo build --release --features driver-airspy,driver-rtlsdr   # with hardware drivers
```

The Raspberry Pi 3 is slow and memory-limited for compiling; build on a faster machine or cross-build
(see [setup](docs/development/setup.md)). More: [Getting started](docs/user-guide/getting-started.md),
[GOES HRIT reception](docs/user-guide/goes-hrit-reception.md),
[SDR configuration](docs/user-guide/sdr-configuration.md).

### What you need to receive GOES HRIT

An SDR (Airspy Mini/R2 or RTL-SDR Blog V3), a dish that works at 1694.1 MHz with a
suitable feed, a low-noise amplifier and filter, and a clear view of the geostationary satellite for your
region. The Antenna Alignment tools above are there to make the aiming step easy.

## Documentation

- [docs/INDEX.md](docs/INDEX.md) — all documentation.
- [User guide](docs/user-guide/INDEX.md) — for station operators.
- [Architecture](docs/architecture/INDEX.md) and [decisions](docs/architecture/decisions/INDEX.md).
- [Hardware tested](docs/hardware/INDEX.md) · [Protocols](docs/protocols/INDEX.md) ·
  [Security](docs/security/baseline.md).
- [Development: standards, build, testing](docs/development/standards.md).

## Roadmap

The project is organised in milestones; the full plan is in
[docs/development/roadmap.md](docs/development/roadmap.md).

**Working today (0.1 → 0.7 scope):** GOES-R HRIT reception, SDR drivers and remote receivers, spectrum and
waterfall, image gallery/viewer/animation, image enhancement and false-colour products, public gallery,
authentication and remote operation, and the antenna alignment tools.

**Planned for 1.0:**

- Remaining security hardening (file protection, broader audit) and long-duration/stress tests.
- Validation on every supported platform (Linux ARM64, Raspberry Pi 3/4, Linux x86_64, Windows; the Raspberry Pi 5 is not tested) and
  performance tuning.
- Publication of the installers ([they are built](docs/operations/packaging.md)); release automation.
- Real-phone validation of the alignment tools and a consolidated user guide.

**After 1.0 — more satellites and protocols** (each is scheduled separately):

- **Meteor-M LRPT** (QPSK, polar orbit) — the first one planned.
- **NOAA APT** (137 MHz) and **NOAA HRPT**.
- **GOES GRB** and **GOES GVAR**; **HimawariCast**; **GK-2A LRIT/HRIT**; other LRIT/HRIT systems.

**After 1.0 — more station features:**

- Antenna **rotator integration** and **automatic satellite tracking**; pass scheduler with automatic reception.
- Configurable alerts; weather-bulletin classification, watch areas and bulletin alerts.
- Georeferencing and map reprojection; temporal animations and comparison; derived meteorological
  products.
- Data export and a public API for third-party applications; multi-station management; external plugins.

Plans change; items are not promises or dates.

## Contributing

Issues and pull requests are welcome at <https://github.com/jmceara/satwebreceiver>. Please run `./run.sh test` (or `.\run.ps1 test`) before sending a
change, add tests with new features and read the [development standards](docs/development/standards.md).
Be aware that anything you contribute is licensed under the GPL-3.0-or-later.

## License

SatWebReceiver is free software, licensed under the GNU General Public License, version 3 or (at your
option) any later version (`GPL-3.0-or-later`). Full text: [LICENSE](LICENSE).

Third-party components and their notices: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Weather data
and imagery you receive belong to their respective operators (NOAA, EUMETSAT, JMA, ...); check their usage
terms before redistributing.

## Acknowledgements

Inspired by and compatible in intent with [goestools](https://github.com/pietern/goestools) by Pieter
Noordhuis, and by the SDR weather-satellite community. Built with Rust, Tokio, Axum, SQLite, React and Vite.
