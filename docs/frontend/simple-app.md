# The Simple mode as an application of its own

What is built of [ADR-046](../architecture/decisions/ADR-046-simple-mode-as-its-own-application.md): the frame, the way in and
out, *Settings* (task 439), the questions of the first run (task 440), the antenna (task 441) and the pictures (task 442). It is what a new viewer sees since task 445. The drawing is the approved mockup, mockups/simple-mode.html. The
code is in `frontend/src/simple/`, the styles in `styles/components/simple-mode.css` (prefix `sm-`, container `sm-app`), the texts
in the section `simpleApp` of both catalogs.

## Addresses and when they are used

| Address | Screen | State |
|---|---|---|
| `/simple` | *Images*, the home | Available |
| `/simple/first-picture` | The last step of the first run; `?later=1` when the antenna was left for later | Available |
| `/simple/antenna` | *Antenna* | Available |
| `/simple/antenna/align` | The alignment on the computer; `?first=1` is step 4 of the first run | Available |
| `/simple/antenna/phone` | The alignment on the phone, opened by the QR code | Available |
| `/simple/settings` | *Settings* | Available |
| `/simple/setup` | The first run | Available: location, satellite and receiver, then the alignment and the wait for the first picture |

- `app/routes.tsx` holds them outside `AppLayout`; `simple/screens.ts` is one file loaded when one of them is opened.
- **Gate.** The mode is *Simple* until the viewer chooses the other. In it `/` leads to `/simple` (`useSimpleRedirect`, in `AppLayout`). In the
  Advanced mode these addresses lead to the full interface. Each change of the mode opens the screen where that side was left,
  with its query. Any other address of the full interface keeps opening its own screen, with the menu; what the registry of ADR-026 calls advanced opens under the *Advanced screen* banner.
- **Dashboard.** It exists only in the Advanced mode, so its widgets have no mode of their own.

## Frame

- **`SimpleApp`** — the name, the three screens (a bar at the bottom, at the top from 960 px) and the signal in a word, which leads to
  *Antenna*. It gives its screens `useStation()` (receivers, receptions, signal) and `useSimpleLayer()` (the sheets and the notice
  after an action).
- **Signal** (`reception.ts`) — good below 500 Viterbi corrections per frame, weak from there, none, receiver unplugged; also
  *Checking* and *Station not answering*, which the mockup does not draw. Read from the decoder every 5 s while the page is visible.
- **`SimpleSheet`** — a question over the page: the focus stays inside, Esc, the cross and a press outside close it, and the control that opened it
  gets the focus back.
- **`pieces.tsx`** — note, switch and choice; **`icons.tsx`** — the drawings of the mockup.

## First run

`/simple` leads to `/simple/setup` while the station has no reception, for whoever has `config.change`. One question per screen, with
the step, the way back and *Continue*; a station that has a reception leads back to `/simple`. Code: `simple/first-run/`.

- **Each answer is saved when the person continues**, so the first run goes on from the first answer missing, in any browser
  (`firstRunStep.ts`): the place in `antenna.station`, the satellite in `satellites.selection`, the receiver as a new reception with
  its settings. A satellite without a place means that the place was skipped.
- **Location** (`PlaceFields.tsx`, also in *Settings*) — the device, a city of a list shipped with the program (`cityList.ts`) or a press on the map
  (`WorldMap.tsx`: drag, zoom, arrow keys), and what was understood: the city, or the closest one within 350 km. No request leaves the
  station. Browsers give the location of the device only by HTTPS or on the computer itself; elsewhere the step says so and the other two ways remain.
- **Satellite** — the answer of `GET /api/v1/antenna/satellites` ([swr-api](../modules/swr-api.md)): all of them, the best one marked and chosen, and the reason of the others.
  Where none can be received, *Continue* stays off and a link beside it leads to the Advanced mode, after the same question as in
  *Settings* (order of the owner, 2026-12-24; not in the mockup).
- **Receiver** — found by the station: one, several, none or in use. The Bias-T is off, and is turned on only after the confirmation.
- The mockup counts six steps with the password, which waits for its approval (task 443): the product shows five.
- Origin of the cities and of the map: [third-party.md](../compliance/third-party.md#cities-and-world-map-of-the-simple-mode-task-440).

## Antenna

Code: `simple/antenna/`. *Antenna* says how the signal is, the Viterbi corrections per frame and where the antenna should point, and leads to the
alignment, which also follows the receiver question of the first run and a change of satellite.

- **On the computer** (`AlignPage.tsx`) — a QR code opens the phone page at the HTTPS address for a phone (`shared/phoneAddress.ts`), or at the address in use without one, and the page follows the phone while it is open
  ([swr-api](../modules/swr-api.md), *Alignment phone*). *Continue without the phone* gives the direction, the height and the signal in words. The code is
  drawn by `qrCode.ts` (byte mode, level L, versions 1 to 5), without a dependency. At an address that only the computer understands (`localhost`) the page
  says so instead of drawing a code that cannot work.
- **On the phone** (`PhonePage.tsx`) — direction, height, signal. **Only a button changes the step**, whatever the sensors read; a direction that moves during
  the height is said and the step stays. It is always dark, has no tabs, and opens even in a browser that uses the Advanced mode.
- **Before the code** — when the phone will not know the certificate the page says which warning it will show and what to touch; by plain HTTP
  without that address, that the phone works there without the compass. Otherwise only the closed question of the mockup. A phone that opened
  the plain address is offered *Use the compass*, which leads to the HTTPS one; the Advanced phone page has the same link
  ([ADR-047](../architecture/decisions/ADR-047-phone-access-by-https.md)).
- **Sensors** — those of the [full alignment](../modules/frontend.md#antenna-alignment-module-task-107). Refused, missing, blocked without HTTPS or not measured from north:
  the page says which and gives the direction and the height in words. A step is right within 3 degrees and stops being right past 5 (direction) or 4 (height).
- **North** — the compass is never used without the correction for the place. While the station has neither the value of the operator nor the magnetic
  model, the page offers to get the model, once, when the person presses ([ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)).
- **Signal** (`level.ts`) — percentage, word and corrections come from one figure and always agree: `(2000 - corrections) / 19`, rounded down. Good from 79 %, which
  is under 500 corrections; excellent from 90 %; no signal without frames.
- **What is missing first** — without a place or without a satellite the page says which and leads to that question.
- **Different from the mockup** — the place is the one of the station, never the one of the phone; the note about north, the missing satellite and the address that a phone cannot
  open are not drawn there; the first run has no way back from this step, because the reception already exists.

## Images

Code: `simple/images/`. The colour pictures of the whole Earth (rules of `pictureTime.ts`, region `FD`, or `Full Disk` in older files), of the satellite of
the reception; those of another one that it relays only while it has none of its own. The animation of the rule is left out, and a scan coloured twice shows once.

- **Newest** — the last picture; "now" only with a signal and less than 100 minutes old, otherwise the hour and that it is the last one. At night it says why the
  colours are gone. Night is the hour of the sun under the satellite.
- **Loading.** The hero shows the light picture (768 px). In full screen it stands in while the large one (2048 px) arrives, with a bar that says the megabytes and the percentage received (`LoadingPicture`). What a viewer asks for is made before what the station prepares by itself.
- **Times and account.** Under the hero and in full screen the moment of the picture is written in UTC and in the clock of the station (`timeZone` of `GET /api/v1/system/info`); the full interface writes the clock of the station after every time in UTC. When the type changes, *Loading* takes the place of the picture until the new one is shown. A *Sign out* button is in the header while someone is signed in.
- **Earlier** — today or yesterday by the clock of the viewer, 12 at first and all when asked. Where pictures did not arrive, a line says how many and between which hours.
- **In motion** — the type of picture chosen above, over *Today*, *Yesterday* or *Everything stored* (at most 60 frames spread over the period, from up to 1000 pictures), stopped at first for whoever asks for less motion. The video is an export of the station (MP4, or GIF where it has no encoder).
- **Share** — the menu of the device, or a copy, where the browser has them (HTTPS); elsewhere the download. The picture is drawn again first, so only its pixels are sent.
- **Download** — the original on a computer. On a telephone (a finger and a small screen) the preview of the station, a JPEG of at most `images.previewMaxSide`, with its
  size, and beside it the original with its own. While the station makes the preview the button waits; without a preview it gives the original.
- **Differences from the mockup** — the size line on a telephone, the lines of the gaps, *Show all*, and the hours of the day instead of 12 chosen ones.
- **Before the first picture** — looking for the signal, receiving, making the picture (both parts of one scan are complete). The place of the picture stays empty: the
  mockup draws a half-made Earth there, which would be a demonstration.
- **Colour pictures** — `images.enhancedProducts` is off on a new installation, and without it there is never a picture here. The first reception made in the Simple mode
  turns it on; a station that has it off says so, with a button.
- **Notices** — receiver unplugged, signal lost (with the hour only when this page saw it go), disk almost full with an estimate of the days left.

## Settings

Every setting uses the endpoints that exist. Without `config.change` (or `storage.manage` for the pictures) a row shows its value
and no *Change*; language, theme and mode belong to the browser and stay.

| Setting | Stored in | Notes |
|---|---|---|
| Location | `antenna.station` | As in the first run |
| Satellite | `pipelines.instances.<name>.satellite`; `satellites.selection` before there is a reception | The offer of the station, as in the first run. A change restarts a running reception and leads to the alignment |
| Receiver | `sdr.devices`, `pipelines.instances.<name>.source` | The settings come from the derivation of the reception setup (`simpleSetup.ts`). Without a reception one is created, once satellite and receiver are known |
| Bias-T | `sdr.devices.<id>.biasTee` | On only after a confirmation whose first button leaves it off. An open receiver changes at once |
| Keep pictures for | policies `composite-usrg-geocolor` and `composite-usrg-geocolor-himawari9` | 2, 7 or 30 days. The size is an estimate from the stored pictures, or 49 MB each and 48 a day ([retention](../operations/retention.md)) |
| Language, theme, mode | preferences of the viewer | As in the full interface |

- *Almost full* is past the error limit of the station, or past its warning limit with less than 10 GB left; it says how many gigabytes are left.
- By order of the owner (2026-12-24; not in the mockup): while no administrator exists, a notice at the top says that anyone on the
  network can change the station and leads to *Administration*; for a signed-in person, *Your account* at the end has *Sign out*.
- A station with more than one live reception changes satellite and receiver in the Advanced mode only, and says so.
- A save on a configuration changed elsewhere is refused with a sentence, and the sheet stays open.

## Types of picture and watermark

*Settings → Pictures* (task 452). **Types of picture** is one switch for each of the seven types (`src/simple/pictureTypes.ts` names their rules), with the newest picture of the type as its example (an empty disc while there is none) and the space they take for the time kept, from the sizes measured on a station. At least one stays on. **Pictures** shows a button for each type when more than one is on; the newest, the earlier ones, the video, the download and the sharing follow it. **Watermark** (`src/simple/watermark.ts`) writes a name and `{time}` in one of four corners and three sizes; the preview lays the text over the newest picture and is not the final rendering. A mark it cannot write is only turned on and off. Both sheets need the permission to change the configuration.

## Tests

`src/simple/**/*.test.ts(x)` (signal, offer, retention, every setting saved and read back, gate, focus, words that ADR-046 leaves out) and
`e2e/simple-app.spec.ts` (the same on the real binary, keyboard, 360, 390, 820 and 1440 px, both themes and languages, accessibility). The
addresses are also in `phone-layout.spec.ts` and `mobile-layout.spec.ts`. The first run: `first-run/cities.test.ts`, `SimpleApp.test.tsx`, `e2e/first-run.spec.ts` and `e2e/first-run-no-satellite.spec.ts`. The notice and *Sign out*: `e2e/simple-account.spec.ts`. The antenna: `antenna/*.test.ts(x)` (no step without a press, sensors refused and missing, word and figure, QR code read back) and `e2e/simple-antenna.spec.ts`.
