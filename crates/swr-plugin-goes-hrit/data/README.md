# Geographic reference data (task 213)

No official data file is shipped yet: this environment had no network access, and a source is not
added to the repository before its licence and version are verified on the download page
([licensing.md](../../../docs/compliance/licensing.md)). What exists:

- the loader `src/geo.rs` and the builder `tools/geo-reference/build_reference.py`;
- a SYNTHETIC fixture in `tests/data/geo/` (square areas with invented codes `XX…`; not geography).

## Sources chosen (to be downloaded and pinned)

| Data | Source | Licence | Status |
|---|---|---|---|
| Public forecast zones and counties (boundaries, names, UGC codes) | NWS "Public Forecast Zones" `z_*.zip` and "US Counties" `c_*.zip` shapefiles, `weather.gov/gis/PublicZones` and `weather.gov/gis/Counties` | Work of the U.S. Government, public domain (to confirm on the page at download) | pending download |
| Place names with coordinates | U.S. Census Bureau Gazetteer, places file (`*_Gaz_place_national.txt`) | Public domain | pending download |

Rejected candidate: GeoNames (CC BY 4.0, needs attribution in the product, covers the world but is
larger than the coverage this task supports). Revisit if non-US places are wanted.

## Reproducing

1. Convert the shapefiles to GeoJSON with the fields `code` (state + `C`/`Z` + three digits) and
   `name` (for example `ogr2ogr -f GeoJSON -simplify 0.001 …`); the Gazetteer file to CSV
   `name,state,lat,lon`.
2. `python tools/geo-reference/build_reference.py --zones z.geojson --places p.csv --source
   "<publisher, files>" --version <label> --date <YYYY-MM-DD> --out ugc-reference.bin`.
3. Record the file size, load time and memory in
   [weather-bulletins.md](../../../docs/protocols/weather-bulletins.md#geographic-reference-data).

The fixture was built with the same command from `synthetic-zones.geojson` and
`synthetic-places.csv`.
