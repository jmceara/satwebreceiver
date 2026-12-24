# The Simple mode as an application of its own

What is built of [ADR-046](../architecture/decisions/ADR-046-simple-mode-as-its-own-application.md): the frame, the way in and
out, and *Settings* (task 439). The drawing is the approved mockup, mockups/simple-mode.html. The
code is in `frontend/src/simple/`, the styles in `styles/components/simple-mode.css` (prefix `sm-`, container `sm-app`), the texts
in the section `simpleApp` of both catalogs.

## Addresses and when they are used

| Address | Screen | State |
|---|---|---|
| `/simple` | *Images*, the home | Says that it is not ready and leads to the gallery, until task 442 |
| `/simple/antenna` | *Antenna* | Says that it is not ready and leads to the alignment, until task 441 |
| `/simple/settings` | *Settings* | Available |

- `app/routes.tsx` holds them outside `AppLayout`; `simple/screens.ts` is one file loaded when one of them is opened.
- **Until task 445 nothing leads to them.** The Simple mode keeps the screens of ADR-026. Opening one of the addresses makes the new
  screens the Simple mode of that browser tab (`sessionStorage`), which is how they are tried. Task 445 sets
  `SIMPLE_SCREENS_ON` in `simple/place.ts` to `true`, and then they are the Simple mode for everyone.
- **Gate.** With the new screens in use, `/` leads to `/simple` in the Simple mode (`useSimpleRedirect`, in `AppLayout`). In the
  Advanced mode the three addresses lead to the full interface. Each change of the mode opens the screen where that side was left,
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

## Settings

Every setting uses the endpoints that exist. Without `config.change` (or `storage.manage` for the pictures) a row shows its value
and no *Change*; language, theme and mode belong to the browser and stay.

| Setting | Stored in | Notes |
|---|---|---|
| Location | `antenna.station` | From the device or typed as coordinates. The city search and the map of the mockup come with task 440 |
| Satellite | `pipelines.instances.<name>.satellite`; `satellites.selection` before there is a reception | `satelliteOffer.ts`: the highest one is the best, from the elevations of `GET /api/v1/antenna/pointing`; from 5 degrees up; under 15 degrees it asks for a clear horizon. A change restarts a running reception and leads to *Antenna*. Task 440 moves the rule to the station |
| Receiver | `sdr.devices`, `pipelines.instances.<name>.source` | The settings come from the derivation of the reception setup (`simpleSetup.ts`). Without a reception one is created, once satellite and receiver are known |
| Bias-T | `sdr.devices.<id>.biasTee` | On only after a confirmation whose first button leaves it off. An open receiver changes at once |
| Keep pictures for | policies `composite-usrg-geocolor` and `composite-usrg-geocolor-himawari9` | 2, 7 or 30 days. The size is an estimate from the stored pictures, or 49 MB each and 48 a day ([retention](../operations/retention.md)) |
| Language, theme, mode | preferences of the viewer | As in the full interface |

- *Almost full* is past the error limit of the station, or past its warning limit with less than 10 GB left; it says how many gigabytes are left.
- A station with more than one live reception changes satellite and receiver in the Advanced mode only, and says so.
- A save on a configuration changed elsewhere is refused with a sentence, and the sheet stays open.

## Tests

`src/simple/**/*.test.ts(x)` (signal, offer, retention, every setting saved and read back, gate, focus, words that ADR-046 leaves out) and
`e2e/simple-app.spec.ts` (the same on the real binary, keyboard, 360, 390, 820 and 1440 px, both themes and languages, accessibility). The three
addresses are also in `phone-layout.spec.ts` and `mobile-layout.spec.ts`.
