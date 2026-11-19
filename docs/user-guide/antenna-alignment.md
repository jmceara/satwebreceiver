# Antenna Alignment

**Antenna Alignment** (menu *Reception*) collects the tools that help point a dish. Today only the **Station**
page exists. The tabs *Antenna*, *Pointing*, *Signal* and *Assistant* say **Not Implemented**: they are shown so
you can see what is coming, and nothing on them is simulated.

## Registering the station

The pointing calculations need to know where the station is. Open the **Station** tab and fill in:

| Field | What to write |
|---|---|
| Name | Optional, up to 64 characters. |
| Latitude and longitude | Decimal degrees (`-23.5`, `-46.6`) or degrees, minutes and seconds (`23°30'0"S`, `46°37'30"W`, or `23 30 0 S`). WGS84 (what a phone or a map reports). North and east are positive. |
| Altitude and what it is measured from | Optional. Meters, from -500 to 9000. Choose *Mean sea level* (a map, usually) or *WGS84 ellipsoid* (raw GNSS height). |
| Time zone | Optional. An IANA name such as `America/Sao_Paulo`. |
| Equipment notes | Optional, up to 500 characters. |

As you type a latitude and a longitude the page shows them again in degrees, minutes and seconds, so you can check
them against another source. Press **Save station** to store the record in the configuration of this station. A
wrong value is shown next to its field and nothing is saved; latitude and longitude have to be given together.

No station is registered until you save one. The station never invents a location: with none stored, the page says
so and the pointing tools will say they need it.

### Using the location of this device

**Use this device's location** asks the browser for its position **only when you press the button** (the browser
will ask your permission). The values go into the form and **nothing is saved** until you press *Save station*.
Check them before saving: a browser on a computer without GPS can be off by kilometers. If the browser refuses or
has no location service, the page says so.

### Removing the station

**Remove station** (after a confirmation) deletes the stored location. The pointing tools then have no location
until you register a station again.

## Your location is personal data

The location is stored only in the configuration file of this station. It is not written to the log above debug
level. Keep that in mind when you copy the configuration file to someone else.
