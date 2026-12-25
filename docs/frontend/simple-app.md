# The Simple mode as an application of its own

What is built of [ADR-046](../architecture/decisions/ADR-046-simple-mode-as-its-own-application.md): the frame, the way in and
out, *Settings* (task 439) and the questions of the first run (task 440). The drawing is the approved mockup, mockups/simple-mode.html. The
code is in `frontend/src/simple/`, the styles in `styles/components/simple-mode.css` (prefix `sm-`, container `sm-app`), the texts
in the section `simpleApp` of both catalogs.

## Addresses and when they are used

| Address | Screen | State |
|---|---|---|
| `/simple` | *Images*, the home | Says that it is not ready and leads to the gallery, until task 442 |
| `/simple/antenna` | *Antenna* | Says that it is not ready and leads to the alignment, until task 441 |
| `/simple/settings` | *Settings* | Available |
| `/simple/setup` | The first run | Available: location, satellite and receiver. The antenna (task 441) and the first picture (task 442) follow |

- `app/routes.tsx` holds them outside `AppLayout`; `simple/screens.ts` is one file loaded when one of them is opened.
- **Until task 445 nothing leads to them.** The Simple mode keeps the screens of ADR-026. Opening one of the addresses makes the new
  screens the Simple mode of that browser tab (`sessionStorage`), which is how they are tried. Task 445 sets
  `SIMPLE_SCREENS_ON` in `simple/place.ts` to `true`, and then they are the Simple mode for everyone.
- **Gate.** With the new screens in use, `/` leads to `/simple` in the Simple mode (`useSimpleRedirect`, in `AppLayout`). In the
  Advanced mode these addresses lead to the full interface. Each change of the mode opens the screen where that side was left,
  with its query. Any other address of the full interface keeps opening its own screen.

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

## Settings

Every setting uses the endpoints that exist. Without `config.change` (or `storage.manage` for the pictures) a row shows its value
and no *Change*; language, theme and mode belong to the browser and stay.

| Setting | Stored in | Notes |
|---|---|---|
| Location | `antenna.station` | As in the first run |
| Satellite | `pipelines.instances.<name>.satellite`; `satellites.selection` before there is a reception | The offer of the station, as in the first run. A change restarts a running reception and leads to *Antenna* |
| Receiver | `sdr.devices`, `pipelines.instances.<name>.source` | The settings come from the derivation of the reception setup (`simpleSetup.ts`). Without a reception one is created, once satellite and receiver are known |
| Bias-T | `sdr.devices.<id>.biasTee` | On only after a confirmation whose first button leaves it off. An open receiver changes at once |
| Keep pictures for | policies `composite-usrg-geocolor` and `composite-usrg-geocolor-himawari9` | 2, 7 or 30 days. The size is an estimate from the stored pictures, or 49 MB each and 48 a day ([retention](../operations/retention.md)) |
| Language, theme, mode | preferences of the viewer | As in the full interface |

- *Almost full* is past the error limit of the station, or past its warning limit with less than 10 GB left; it says how many gigabytes are left.
- By order of the owner (2026-12-24; not in the mockup): while no administrator exists, a notice at the top says that anyone on the
  network can change the station and leads to *Administration*; for a signed-in person, *Your account* at the end has *Sign out*.
- A station with more than one live reception changes satellite and receiver in the Advanced mode only, and says so.
- A save on a configuration changed elsewhere is refused with a sentence, and the sheet stays open.

## Tests

`src/simple/**/*.test.ts(x)` (signal, offer, retention, every setting saved and read back, gate, focus, words that ADR-046 leaves out) and
`e2e/simple-app.spec.ts` (the same on the real binary, keyboard, 360, 390, 820 and 1440 px, both themes and languages, accessibility). The three
addresses are also in `phone-layout.spec.ts` and `mobile-layout.spec.ts`. The first run: `first-run/cities.test.ts`, `SimpleApp.test.tsx`, `e2e/first-run.spec.ts` and `e2e/first-run-no-satellite.spec.ts`. The notice and *Sign out*: `e2e/simple-account.spec.ts`.
