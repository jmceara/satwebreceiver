# swr-satellite

Satellite Manager (`crates/swr-satellite`), layer 3 ([modules.md](../architecture/modules.md)).
Operator guide: [satellite-manager.md](../user-guide/satellite-manager.md). Requirements:
[plugins-satellites.md](../requirements/plugins-satellites.md#satellite-profiles).

## Purpose and state

Defines the satellite profile contract, separate from the protocol that decodes the satellite, and the
selection of the active satellite per pipeline. `Available` (task 165): the contract and its
validation, the loader of built-in profiles, the operator overrides, the selection rules and the
service the API reads. The built-in list holds the verified GOES-R profiles
(GOES-16, GOES-18, GOES-19; task 167). The product never lists a satellite it has no verified data for;
with an empty list the interface says so.

## Layer and allowed dependencies

Layer 3. May depend on `swr-core` and `swr-config` (it reads the `Satellites` section type and the
identifier and frequency limits). It has no dependency on the API, the plugins or the pipelines.
Enforced by the manifest and `crates/app/tests/dependency_direction.rs`. Third-party crates: `serde`,
`serde_json`, `thiserror`, all already pinned for the workspace, and `sgp4` 2.4.0 (task 110, the orbital data below).

## Exclusive resource

None. The profile files are embedded in the binary; the selection and the overrides live in the
`satellites` section of `satwebreceiver.json`, which only `swr-config` writes.

## Profile contract

A profile is a JSON file, `schemaVersion` 3 (`PROFILE_SCHEMA_VERSION`; versions 1 and 2 are still read,
see [Schema versions](#schema-versions)), at most 64 KiB, with no
unknown field. Every value checked against a technical source is a **verified value**:
`{ "value": ..., "source": "...", "verifiedOn": "YYYY-MM-DD" }`. A verified value without a source or
with a date that is not a calendar date makes the profile invalid ([requirements](../requirements/plugins-satellites.md#satellite-profiles)).

| Field | Meaning |
|---|---|
| `schemaVersion` | Version of the file format, 1 to 3; any other value is refused |
| `id` | Identifier, unique among profiles: lowercase letters, digits and hyphens, 1 to 64 characters |
| `name`, `operator` | Display name; operator or agency (at most 256 characters) |
| `profileVersion` | Version of the content, from 1; raised whenever a verified value changes |
| `synthetic` | Optional, default `false`: the profile is an invented example, not data about a satellite |
| `orbit` | `{"type": "geostationary", "longitudeDegrees": <verified, -180 to 180>}` or `{"type": "other", "orbitalDataReference": <verified text>}` (the position comes from orbital data, Phase 11) |
| `status` | Verified operational status: `transmitting`, `standby`, `not-transmitting` or `decommissioned` |
| `transmissions` | 1 to 16 entries (below) |
| `noradId` | Optional (version 2): the NORAD catalog number as a verified value, 1 to 999999999; it finds the orbital elements of the satellite (task 110). Absent when it is not verified |
| `pointingNotes` | Optional (version 2): notes for pointing the antenna, up to 500 characters |

A transmission: `id` (unique in the profile), `plugin` (identifier of the **protocol plugin**; the
profile never copies protocol parameters), `frequencyHz` (verified, 1 MHz to 40 GHz),
`polarization` (`horizontal`, `vertical`, `right-hand-circular`, `left-hand-circular`), the optional
`symbolRateReference` (the name of the symbol rate in the plugin, for protocols whose rate differs per
satellite; the value is the plugin's) and the optional `modeReference` (version 3, task 291: the name of
the transmission mode in the plugin, an identifier, for protocols whose modulation or coding differs per
satellite; the mode's values are the plugin's, and a satellite that changes mode gets a new
`profileVersion`, not a code change).

`parse_profile(text)` returns the profile or **every** reason it is not accepted, each naming the
field (for example ``"`transmissions[0].frequencyHz.source` is required"``). `validate_profile` is the
same check on a parsed value.

## Schema versions

Version 2 (task 109) adds `noradId` and `pointingNotes`, the data the Antenna Alignment module needs to
point at a satellite; the orbit type and the nominal longitude were already in `orbit`. Version 3 (task 291)
adds the transmission's `modeReference`. **Migration:** a version 1 or 2 file is read as a version 3 profile
with the fields of the later versions unset (`Profile::schema_version` is 3 after parsing, so nothing
downstream sees several shapes); a version 1 file that carries `noradId` or `pointingNotes`
(`POINTING_SCHEMA_VERSION` 2), or a version 1 or 2 file that carries `modeReference`, is refused, and any
version outside 1 to 3 is refused. The GOES files are version 2, the Meteor files version 3. The field is
written by the API only when set (the GOES profiles serialize as before). There is no parallel list for
pointing: the profiles stay the single source of verified data.

**Operator-defined satellites for pointing only** are not profiles and have no transmission or plugin:
they are stored in `antenna.pointing` ([swr-config](swr-config.md#pointing-record-task-109)), marked as
the operator's own on the Satellite page, and an operator identifier that a built-in profile already has
is never listed.

## Built-in profiles

Data files under `crates/swr-satellite/profiles/`, embedded at build time with `include_str!` through
`BUILTIN_PROFILES` (file name and text). **Adding a satellite is adding a file and one line to that
list**; a test fails when a file of the directory is not listed. `Catalog::builtin()` validates them at
startup: a file that fails (or repeats the identifier of an earlier profile) is **skipped and reported**
(`Catalog::skipped()`: file name and reasons); the composition root logs each one as a warning and the
application still starts. The Satellite Manager screen lists the skipped files. Profiles are sorted
by identifier.

The built-in profiles are the GOES-R series satellites (task 167) the Meteor-M satellites (task 291) and JCSAT-2B (task 374), the last two below. The GOES-R ones were verified on **2026-11-12** against
the NOAA OSPO pages below. Each carries `profileVersion` 1, a single transmission `hrit` that names the
plugin `goes-hrit` (the protocol parameters are in [../protocols/goes-hrit.md](../protocols/goes-hrit.md),
never copied into a profile), and the source and date of the longitude, the status and the frequency.
No Rust code names a satellite; a test scans the other crates for satellite names. Adding a future
GOES-R satellite is a new profile file and one line.

| Profile | Role | Longitude | Status | Frequency |
|---|---|---|---|---|
| `goes-19` | GOES-East, operational since 2025-04-07 | 75.2° W | `transmitting` (OSPO status page: "Operational East"; active in the GOES-E column of the HRIT virtual channel table) | 1694.1 MHz, vertical |
| `goes-18` | GOES-West | 137.0° W | `transmitting` ("Operational West"; active in the GOES-W column) | 1694.1 MHz, vertical |
| `goes-16` | On-orbit spare ("On-Orbit Storage", backup) | 104.7° W as of June 2025, possibly out of date | `standby`: absent from the HRIT virtual channel table; transmission of HRIT **not confirmed** | 1694.1 MHz is the GOES-R series value; the page does not state it for GOES-16 itself |

**NORAD catalog numbers** (task 109), verified on **2026-11-19** against public satellite catalogs
(SatNOGS DB, in-the-sky.org, KeepTrack; the three agree): GOES-16 **41866**, GOES-18 **51850**, GOES-19
**60133**. A catalog is a secondary source, not an agency publication; the number is only a key to the
orbital elements and is not used for a calculation here.

Sources: NOAA OSPO GOES status page (`ospo.noaa.gov/operations/goes/status.html`, updated
2026-11-05) for role, longitude and status; NOAA OSPO HRIT/EMWIN page
(`ospo.noaa.gov/operations/goes/hrit/index.html`, tables "Updated 03/11/2026") for the downlink and the
virtual channel table. The OSPO status page does not state which satellites transmit HRIT/EMWIN; that
comes from the HRIT page. The NWS EMWIN transition page (`weather.gov/emwin/transition`) was also
consulted: it is outdated (it describes GOES-16 as "will be operational in 2017") and was not used. WMO
OSCAR was not consulted. Sources agree on the roles; no disagreement had to be resolved.

**First-use suggestion:** the first transmitting profile in identifier order, `goes-18`. This follows
the verified status only, not the station location; the operator chooses (a station in the east of the
Americas will normally select `goes-19`). `goes-16` is never suggested; selecting it shows its status.

**Meteor-M profiles** (task 291), verified on **2026-11-22** against the sources of the protocol document
[meteor-lrpt.md](../protocols/meteor-lrpt.md) (WMO OSCAR, SatNOGS observations, CelesTrak elements), schema
version 3, `profileVersion` 1, orbit `other` referencing the NORAD number, status `transmitting`, one
transmission `lrpt` naming the plugin `meteor-lrpt` at 137.9 MHz, right-hand circular, `modeReference`
`oqpsk-72k`, and pointing notes for the 137 MHz omnidirectional antenna:

| Profile | NORAD | Notes |
|---|---|---|
| `meteor-m2-3` | 57166 | OSCAR: operational with limitations (X-band failed, LRPT not affected); its LRPT antenna did not deploy properly, so the signal fades during a pass (in the pointing notes) |
| `meteor-m2-4` | 59051 | OSCAR: operational |

**JCSAT-2B profile** (task 374), verified on **2026-12-23** against the sources of
[himawaricast.md](../protocols/himawaricast.md#sources) and public satellite catalogs (NORAD number): `jcsat-2b`, 154° E,
`transmitting`, one transmission `himawaricast` naming the plugin `himawaricast` at 4 148 MHz, horizontal. It is the
satellite that is **received**; the images are listed under the one that made them
([why](../protocols/himawaricast.md#profile-transmitter-and-imager)). No receiver tunes 4 148 MHz: the operator sets the
frequency after the LNB as the frequency override, as the pointing notes say.

Passes of both Meteor-M are predicted from their orbital data like any non-geostationary satellite
([Pass prediction](#pass-prediction)). The first-use suggestion stays `goes-18`: the Meteor profiles sort
after the GOES ones.

The synthetic example `tests/data/synthetic-example.json` (`"synthetic": true`, invented values and
sources) is used by the tests, is **not** in `BUILTIN_PROFILES` and never reaches the product list.

## Overrides

`satellites.frequencyOverrides` replaces the verified frequency of one transmission:
`{ "<profile id>/<transmission id>": <hertz> }` (1 MHz to 40 GHz, at most 64 entries, validated by the
configuration gate). The profile is never edited: `effective_transmissions` returns, per transmission,
the frequency in effect, the verified frequency and `overridden`; the interface shows an override as
such, next to the verified value. An entry that matches no loaded profile or transmission is not
applied and is reported (`ignored_overrides`: `invalid_key`, `unknown_profile`, `unknown_transmission`).
No other profile value can be overridden: a different orbit, status or plugin is a different profile.

## Selection

`satellites.selection` is `{ "<pipeline id>": "<profile id>" }`. No pipeline exists yet (Phase 7), so
the stored key is the **pipeline identifier** and the identifier used until pipelines give their own
is `default` (`DEFAULT_PIPELINE_ID`). Rules (`selection.rs`):

- Nothing is selected until the operator selects. **First use:** the suggestion is the first
  transmitting profile in identifier order. It is shown as a suggestion (`source: "suggested"`), is
  never stored or applied by itself, and exists only while no valid selection is stored. With no
  transmitting profile (or none loaded) nothing is suggested (`source: "none"`).
- A satellite that is not transmitting (`standby`, `not-transmitting`, `decommissioned`) is **never
  suggested**. The operator can still select one; the selection answers with its status and
  `notTransmitting: true`, and the screen says so.
- A stored selection whose profile is not loaded (a profile removed in an update) is **stale**: it is
  reported (`staleProfileId`), not used, and the suggestion shows instead.
- `SatelliteManager::select` returns the new `satellites` section; it saves nothing. The API saves it
  through `ConfigManager::apply_document` with the revision of the configuration (`ETag`/`If-Match`),
  so there is one persistence mechanism. A change of the section publishes the configuration change
  event for `satellites`; there is no separate event.

## Configuration options

Added to the `satellites` section ([configuration.md](../operations/configuration.md#options)):
`selection` and `frequencyOverrides`. Both are read from the file only (no environment variable), take
effect without a restart, and are marked as affecting the reception (changing the satellite of a
running pipeline changes what is received). `swr-config` checks only their shape and limits; whether a
profile exists is decided here, so an option naming a missing profile is reported, not rejected.

## API and interface

Resources in [swr-api.md](swr-api.md#satellites): `GET /api/v1/satellites`,
`GET /api/v1/satellites/{id}`, `PUT /api/v1/satellites/selection/{pipeline}`. Screen:
[frontend.md](frontend.md#satellite-manager-module).

## Errors

| Code | Class | Meaning |
|---|---|---|
| `satellite.unknown_profile` | `not_found` | No loaded profile has this identifier |
| `satellite.invalid_identifier` | `invalid_input` | A pipeline or profile identifier is not valid |

## Tests

`cargo test -p swr-satellite`: the three GOES profiles load, carry a source and date on every verified field, share the `goes-hrit` plugin, only transmitting satellites are suggested and no other crate names a satellite (`tests/goes_profiles.rs`); the two Meteor profiles load in a non-geostationary orbit with their NORAD number, sources and dates, name the `meteor-lrpt` plugin and the mode `oqpsk-72k`, and leave the suggestion unchanged (`tests/meteor_profiles.rs`); the transmission mode needs version 3 and an identifier, versions 1 and 2 migrate (`profile.rs`); valid profile; missing source or verification date, wrong or missing
schema version, unknown fields and wrong types, range and format of every value, orbit `other`,
real calendar dates, serialization round trip (`profile.rs`); the embedded list matches the files of
the directory, every built-in profile is valid and not synthetic, sorting, invalid sources skipped and
reported without stopping the others, repeated identifier, empty catalog (`catalog.rs`); overrides
applied and identified, the profile untouched, entries that match nothing reported (`overrides.rs`);
suggestion rules (non-transmitting never suggested), first use not stored, selecting a silent satellite,
stale selection, pipelines listed (`selection.rs`); the manager overview, selection, refusals and JSON
shape (`manager.rs`); error codes. API contract tests: `crates/swr-api/tests/satellites.rs`
(samples `tests/data/api/satellites-list.json`, `satellite-detail.json`, `satellite-selected.json`).
Configuration options: `crates/swr-config/tests/validation.rs` and `tests/loader.rs`.

## Orbital data

Task 110, [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md). `src/orbit/` is **pure**: no file, no
database and no network. The store is [swr-storage.md](swr-storage.md#orbital-elements), the resources are
[swr-api.md](swr-api.md#orbital-data), the HTTP client and the scheduled refresh are in `app`
([app.md](app.md#orbital-data-refresh)), the options are [swr-config.md](swr-config.md#orbital-data-record-task-110).
Operator guide: [antenna-alignment.md](../user-guide/antenna-alignment.md#orbit-page).

| Piece | What it does |
|---|---|
| `elements.rs` | `parse(format, text, now)` reads TLE (two lines, or three with a name, `0 ` prefix accepted) or OMM JSON (one object or a list) and validates **every entry**: the line checksums, the NORAD number (1 to 999 999 999), an epoch not before 1957-10-04 and not more than a day after `now`, finite values, inclination 0 to 180, eccentricity below 1, mean motion above 0 and at most 20 revolutions a day, and that the propagator initializes and gives a position at the epoch. One bad entry never hides the good ones: the `ParseReport` has the `accepted` entries (with the **original text**) and the `rejected` ones (position, label, reason with a stable code `orbital.bad_checksum`, `orbital.malformed`, `orbital.epoch_in_future`, `orbital.epoch_implausible`, `orbital.norad_out_of_range`, `orbital.invalid_elements`); a whole input that cannot be read is an `InputError` (`orbital.input_too_large` over 1 MiB, `orbital.input_too_many` over 1 000 entries, `orbital.not_json`, `orbital.no_elements` for a text with nothing recognizable, which is how a source answers for an unknown catalog number). OMM in XML is not read |
| `age.rs` | `epoch_age(epoch, now)` and `age_state(age, warn_after_days)`: `fresh` or `warning` (the age is **greater than** the threshold). The age is counted from the **epoch**, not from the fetch |
| `propagate.rs` | `Propagator::new(&OrbitalElements)`, `teme_at_minutes(minutes)` and `at(time)`: SGP4/SDP4 in the `sgp4` crate's **AFSPC compatibility mode** (WGS72 and the sidereal expression the element sets are fitted with). `State` has the TEME position and velocity (km, km/s), the **ECEF** position (a rotation by the Greenwich mean sidereal time, UTC taken as UT1, no polar motion: meters to tens of meters) and the sub-satellite point on the WGS84 ellipsoid |
| `fetch.rs` | The `Fetcher` contract (`get(url, limits) -> text`, limits: 2 MiB, 20 s), `FetchError` (`orbital.fetch_status`, `fetch_too_large`, `fetch_timeout`, `fetch_network`, `fetch_not_text`) and `source_requests(source, norad_ids)`: one request per satellite for a URL with `{noradId}`, otherwise one request |

**Tests.** Parsing and validation (valid with and without a name, a damaged checksum next to good entries, malformed, a missing second line, no elements, the bounds, OMM out of range, the epoch against the clock);
the propagation against the **official verification vectors** of "Revisiting Spacetrack Report #3" (near earth 00005 at 0, 360, 720, 1080 and 1440 minutes; the geosynchronous 24208 and 26900; the Molniya 08195,
which uses the deep space resonance code) to 1e-6 km in position and 1e-9 km/s in velocity, the sidereal time of Vallado's example 3-5, the sub-satellite point of a geostationary satellite and the geodetic
conversion; the age threshold; the URL expansion and the error codes. `cargo test -p swr-satellite`.

## Pointing geometry

Tasks 111 and 112 (`src/pointing/`). **Pure** double-precision code: no file, database or network; the HTTP resource is
[swr-api.md](swr-api.md#pointing). Every angle is in degrees, every length in kilometers, azimuth from **true north, clockwise** (east is 90).

| Function | What it does | Reference |
|---|---|---|
| `geodetic_to_ecef_km(lat, lon, height)` | WGS84 geodetic to Earth-fixed coordinates: `N = a / sqrt(1 - e2 sin^2 lat)`, `x = (N + h) cos lat cos lon`, `y = (N + h) cos lat sin lon`, `z = (N (1 - e2) + h) sin lat`, with `a` = 6378.137 km and `f` = 1/298.257223563 | NIMA TR8350.2 (WGS84), Vallado, *Fundamentals of Astrodynamics and Applications*, section 3.2 |
| `geostationary_ecef_km(longitude)` | The nominal position: on the equator at `GEO_RADIUS_KM` = 42 164.17 km, the radius of a circular orbit with a period of one sidereal day (86 164.0905 s) | Kepler's third law with mu = 398 600.4418 km^3/s^2; the test recomputes it |
| `topocentric(station, ecef)` | The vector from the station to the satellite in the local frame: `east = -sin lon dx + cos lon dy`, `north = -sin lat cos lon dx - sin lat sin lon dy + cos lat dz`, `up = cos lat cos lon dx + cos lat sin lon dy + sin lat dz` (`up` is the **ellipsoid normal**) | Vallado, section 4.4 (the SEZ and ENU frames) |
| `Topocentric::azimuth_deg()` | `atan2(east, north)` in [0, 360); `None` when the horizontal distance is under 1 mm, that is when the satellite is at the zenith | |
| `Topocentric::range_km()` | The slant range, `sqrt(east^2 + north^2 + up^2)`: the "estimated distance" of the specification | |
| `Topocentric::elevation_deg()` | The geometric elevation above the local horizontal plane, `atan2(up, horizontal)`, from -90 to 90 (negative below the horizon); no atmosphere | Vallado, section 4.4 |
| `refraction_deg(elevation)` | The refraction to **add** to a geometric elevation, Sæmundsson's formula `R = 1.02 / tan(h + 10.3 / (h + 5.11))` arcminutes (`h` in degrees): 0.48 degrees at the horizon, 0.09 at 10, 0.017 at 45; standard weather (1010 hPa, 10 degrees Celsius), so an approximation; not applied under -1 degree. Off by default and labelled with its model wherever it is shown | Sæmundsson, *Sky and Telescope* 72 (1986), in Meeus, *Astronomical Algorithms*, 2nd edition, chapter 16 |
| `visibility(elevation, mask)` | `belowHorizon` (under 0), `belowMask` (from 0 up to the mask, the mask excluded), `visible` (at or above the mask); judged on the apparent elevation when the refraction is on. `is_low` flags a visible satellite under `LOW_ELEVATION_WARNING_DEG` = 10 | |
| `skew_deg(station, ecef)` | The polarization skew of a **geostationary** satellite with a linear polarization, in (-90, 90]: the angle from the local vertical to the Earth's axis, both projected on the plane perpendicular to the line of sight (the plane of the wave), modulo 180 degrees; the same rotation serves vertical and horizontal polarization. **Positive is counter-clockwise seen from behind the dish looking toward the satellite**: for a station in the northern hemisphere a satellite to the east gives a positive skew, one to the west a negative one; the southern hemisphere is the reverse. `None` at the zenith | The closed form for a spherical Earth, `atan(sin d / tan phi)`, standard in satellite-communications texts (Maral and Bousquet); the vector form is the same angle on the ellipsoid |
| `magnetic_azimuth_deg(true, declination)` | `true - declination`, wrapped: what a magnetic compass reads. The declination is positive when magnetic north lies **east** of true north | Standard convention (NOAA/NCEI) |

**Station height.** The registered height is taken as a height above the ellipsoid. A height above mean sea level differs from it by the geoid undulation (at most about 110 m), which moves an angle to a
geostationary satellite by less than a thousandth of a degree and the range by that many meters: below any antenna beamwidth, so the height reference is not converted.

**Magnetic declination.** The operator may enter it in `antenna.pointing.magneticDeclinationDeg` (with `magneticDeclinationSource`); without it the pointing uses the **World Magnetic Model**
(`src/magnetic.rs`, [ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)). `WmmModel::parse` reads a `WMM.COF` file (header with epoch, name and release date; lines `n m g h ġ ḣ`; degree 1 to 16;
at most 256 KiB; anything else refused); `declination_deg(lat, lon, height_km, year)` evaluates the main field with the equations of the WMM technical report (WGS 84 geodetic to geocentric, Schmidt
semi-normalized associated Legendre functions by recursion, the secular variation added linearly from the epoch, the field rotated back to the geodetic frame) and returns `atan2(Y, X)` east positive;
`None` outside the validity (epoch to epoch + 5 years), at a pole or for a value that is not finite. `extract_cof` takes the `.COF` entry out of the zip archive NOAA publishes (central directory, stored
or DEFLATE through `miniz_oxide`, every size bounded, 1 MiB archive limit); `decimal_year` converts a time. `WMM_SOURCE_URL` is the WMM2025 archive. The coefficients are never copied into the project:
the station downloads them on request (`swr-api`, [magnetic model](swr-api.md#magnetic-model)). Tests: an axial dipole gives zero everywhere; a tilted dipole on the equator and a degree-2 sectoral term match
their closed forms to 1e-9 degree, with the secular variation and the height; validity, poles, invalid files, archives stored and deflated, damaged ones, and decimal years. The comparison with the official
NOAA test values is `tests/wmm_reference.rs` (`ext_wmm2025_declination_matches_the_published_test_values`, external data `wmm2025-cof-and-test-values`: the archive of
`WMM_SOURCE_URL` extracted into the folder named by `SWR_WMM_DIR`; nothing of it is committed). It takes the coefficient file out of the real archive with `extract_cof` and compares the declination at the 100
points of `WMM2025_TestValues.txt`: run on 2026-11-21 (Windows x86_64), all 100 within 0.0050° of the published two-decimal values. Without a declination and without a valid model there is no magnetic azimuth: nothing is guessed.

**Tolerances and tests.** Exact (1e-9 degrees, 1e-6 km): a station on the equator (due east or west; the range is the third side of the triangle of the Earth's equatorial radius, the orbit radius and the angle
between them), a station straight under the satellite (the range is the height of the orbit, the azimuth is undefined), stations on the satellite's meridian (due south in the north, due north in the south),
the height of the station, the declination arithmetic and its wrapping. Elevation: exact on the equator (`tan(el) = (cos d - a / R) / sin d`, with `a` the equatorial radius, including the 81.3 degree limit of the visible arc and 90 degrees under the satellite) and within **0.3 degrees** of the spherical closed form for nine pairs (the geocentric and geodetic latitudes differ by up to 0.19 degrees); refraction at 0, 10, 45 and 90 degrees and its monotonic decrease, nothing under -1 degree; the three visibility states with an inclusive mask; the low-elevation flag. Skew: zero on the satellite meridian, 90 degrees on the equator off the meridian, the sign in each hemisphere and side (mirror images equal), within **0.5 degrees** of `atan(sin d / tan phi)` for nine pairs, none at the zenith.
Against the **closed form for a spherical Earth** (`A = 180 - atan(tan d / sin phi)` in the northern hemisphere, `atan(tan d / sin |phi|)`
east and `360 -` it west in the southern hemisphere, with `d` the satellite longitude minus the station longitude) for nine station and satellite pairs in both hemispheres, east and west of the satellite: within
**0.25 degrees** (the flattening of the ellipsoid moves the angle by under 0.1 degree). `cargo test -p swr-satellite`.

## Pass prediction

Task 208 (`src/pointing/passes.rs`). **Pure**: the satellite position is a function of time given by the caller (in the station, the SGP4
propagator of [Orbital data](#orbital-data) turned to the Earth-fixed frame), the window is given, no clock, file or network is read. The HTTP
resource is [swr-api.md](swr-api.md#pass-prediction).

`predict_passes(position, station, PassOptions)` returns the passes in rise order. `PassOptions`: the window (`start_unix`, `end_unix`), the
minimum elevation, an optional `HorizonMask`, the refraction switch (the elevation is the apparent one when it is on, as in [pointing](#pointing-geometry)),
the number of points of the sky path and an optional frequency for the Doppler shift.

- **Clearance.** `elevation - max(minimum, mask(azimuth))`. `HorizonMask` joins its (azimuth, elevation) points by straight lines around the full
  circle (through north), is constant with one point and zero with none; at the zenith (no azimuth) only the minimum applies.
- **Search.** The clearance is sampled every `SCAN_STEP_S` = 30 s; each change of sign is a rise or a set, refined by bisection to
  `TIME_TOLERANCE_S` = 0.05 s. A grazing pass positive only between two samples is caught at the sampled local maximum (all three samples at or
  under zero): golden-section search for the maximum; when it clears, both crossings are found around it. A pass already up at the start or still
  up at the end of the window is cut there and flagged (`starts_before_window`, `ends_after_window`).
- **Pass.** The culmination is the maximum elevation between rise and set: 24 samples to bracket it, then golden section to 0.005 s (near the
  zenith the elevation peaks sharply: 0.005 s is about 0.003°). Each point (`PassPoint`) has the time, the azimuth (`None` at the zenith), the
  elevation, the range, the range rate (central difference over ±0.5 s) and, with a frequency, the first-order Doppler shift `-f · rate / c`
  (`SPEED_OF_LIGHT_KM_S`); positive while the satellite approaches. `Direction` is `Northbound` (ascending) or `Southbound` (descending), from
  the sign of the change of the Earth-fixed `z` around the culmination. The path is evenly spaced in time from rise to set.

**Tolerances and tests** (`cargo test -p swr-satellite passes`). The reference is an **independent scan of the same orbit every second** (no
root finding; the maximum sampled again every 0.01 s around the highest second) over 48 h for a sun-synchronous orbit like NOAA's (fixed TLE,
epoch 2026-11-16T12:00Z) from Sao Paulo and Greenwich: the same passes, every rise and set within the second of the scan (bisection to 0.05 s),
the maximum elevation within **0.01°** (0.1° when the highest point is a masked end, where the elevation changes by up to 0.05° a second).
Also: a 20° minimum (fewer passes, ends at 20°), a horizon mask with a hill (the ends lie on the mask at their azimuth), the mask
interpolation through north, an orbit inclined 5° never seen from 70° N but seen from the equator, a pass straight over the station
(above 89°, the azimuth turns by 180°), the window cutting a pass at either edge and an empty window, the Doppler shift at 137.1 MHz
(positive at rise, about zero at the culmination, negative at set, under 3.5 kHz, decreasing along the path), and the refraction
lengthening every pass. The SGP4 positions themselves are checked against the official verification vectors ([Orbital data](#orbital-data)).
**No third-party pass predictor (Gpredict, Skyfield, PREDICT) was available to compare with**: that comparison is pending (task 208 log).

## Not delivered

Pipelines that consume the selection (Phase 7); the display of the angles (task 113); the protocol parameters, which belong to the plugins.
