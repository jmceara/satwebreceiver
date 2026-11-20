// SPDX-License-Identifier: GPL-3.0-or-later

import type { Pointing } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useOrbitText } from './OrbitReports';
import type { Tolerance } from './pointingModel';

/** One line of the readout or of the summary: a name and its value, both already translated. */
export interface PointingRow {
  readonly id: string;
  readonly label: string;
  readonly value: string;
}

/** Everything the page and the summary show about one pointing, as text. The station location is never in it: the API does not send it. */
export interface PointingTexts {
  readonly header: readonly PointingRow[];
  readonly angles: readonly PointingRow[];
  readonly tolerance: readonly PointingRow[];
  readonly position: readonly PointingRow[];
  /** The warnings that apply, as sentences: not visible, below the mask, low elevation, old orbital elements. */
  readonly warnings: readonly string[];
  /** The closing remarks: everything is calculated, the position is not the real one. */
  readonly notes: readonly string[];
}

const P = 'antennaAlignment.pointing.';

/** The texts the Pointing page builds from the values of the API. */
export function usePointingText() {
  const { t, formatNumber } = useI18n();
  const orbit = useOrbitText();
  const key = (suffix: string) => `${P}${suffix}` as TranslationKey;
  /** The texts of the skew are those of the indicator, so the drawing and the readout say the same. */
  const skewKey = (suffix: string) => `indicators.skew.${suffix}` as TranslationKey;
  const one = (value: number) => formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 });

  const degrees = (value: number) => t(key('units.degrees'), { value: one(value) });
  const km = (value: number) => t(key('units.km'), { value: formatNumber(Math.round(value)) });
  const age = (seconds: number, state: 'fresh' | 'warning', days: number) =>
    `${orbit.age(seconds)} (${state === 'fresh' ? t(key('age.fresh')) : t(key('age.old'), { days })})`;
  /** The source of a declination: the default the server writes is translated, anything else is the operator's own text. */
  const declinationSource = (source: string) => (source === 'operator input' ? t(key('declination.operatorInput')) : source);

  function skew(p: Pointing): string {
    const { skew: s } = p;
    if (s.state !== 'available' || s.deg === null) {
      const state = t(skewKey(s.state === 'unavailable' ? 'unavailable' : 'notApplicable'));
      const reasons = ['notGeostationary', 'circularPolarization', 'atZenith'];
      return s.reason !== null && reasons.includes(s.reason)
        ? `${state}: ${t(skewKey(`reasons.${s.reason}`))}`
        : state;
    }
    const direction = s.deg === 0 ? 'zero' : s.deg > 0 ? 'ccw' : 'cw';
    const polarization = s.polarization === null ? t(skewKey('polarizationNone')) : t(skewKey('polarization'), { value: t(skewKey(`polarizations.${s.polarization}`)) });
    return `${degrees(s.deg)} (${t(skewKey(`directions.${direction}`))}). ${polarization}`;
  }

  function visibility(p: Pointing): string {
    const mask = formatNumber(p.visibility.maskDeg, { maximumFractionDigits: 1 });
    switch (p.visibility.state) {
      case 'visible':
        return t(key('visibility.visible'), { mask });
      case 'belowMask':
        return t(key('visibility.belowMask'), { mask });
      case 'belowHorizon':
        return t(key('visibility.belowHorizon'));
    }
  }

  function build(p: Pointing, tolerance: Tolerance): PointingTexts {
    const { azimuth, elevation, magneticDeclination } = p;
    const refraction = elevation.refraction;
    const kind = t(key(`kinds.${p.satellite.kind}`));

    const header: PointingRow[] = [
      { id: 'satellite', label: t(key('rows.satellite')), value: t(key('rows.satelliteValue'), { name: p.satellite.name, kind }) },
      { id: 'time', label: t(key('rows.time')), value: orbit.time(p.time) },
    ];

    const trueAzimuth = azimuth.defined && azimuth.trueDeg !== null ? degrees(azimuth.trueDeg) : t(key('azimuth.undefined'));
    let magnetic: string;
    if (!azimuth.defined) magnetic = t(key('azimuth.undefined'));
    else if (azimuth.magneticDeg === null) magnetic = t(key('azimuth.magneticNone'));
    else magnetic = degrees(azimuth.magneticDeg);
    const declination =
      magneticDeclination === null
        ? t(key('declination.none'))
        : t(key('declination.value'), { value: degrees(magneticDeclination.deg), source: declinationSource(magneticDeclination.source) });
    const refractionText = refraction.enabled
      ? t(key('refraction.on'), { model: refraction.model, value: formatNumber(refraction.deg, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) })
      : t(key('refraction.off'), { model: refraction.model, value: formatNumber(refraction.deg, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) });

    const angles: PointingRow[] = [
      { id: 'azimuthTrue', label: t(key('rows.azimuthTrue')), value: trueAzimuth },
      { id: 'azimuthMagnetic', label: t(key('rows.azimuthMagnetic')), value: magnetic },
      { id: 'declination', label: t(key('rows.declination')), value: declination },
      { id: 'elevationGeometric', label: t(key('rows.elevationGeometric')), value: degrees(elevation.geometricDeg) },
      { id: 'refraction', label: t(key('rows.refraction')), value: refractionText },
    ];
    if (elevation.apparentDeg !== null) {
      angles.push({ id: 'elevationApparent', label: t(key('rows.elevationApparent')), value: degrees(elevation.apparentDeg) });
    }
    angles.push(
      { id: 'elevationUsed', label: t(key('rows.elevationUsed')), value: degrees(elevation.usedDeg) },
      { id: 'range', label: t(key('rows.range')), value: km(p.rangeKm) },
      { id: 'skew', label: t(key('rows.skew')), value: skew(p) },
      { id: 'visibility', label: t(key('rows.visibility')), value: visibility(p) },
    );

    const toleranceRows: PointingRow[] = [
      {
        id: 'tolerance',
        label: t(key('rows.tolerance')),
        value: tolerance.ok
          ? t(key('tolerance.value'), {
              half: one(tolerance.halfDeg),
              beamwidth: one(tolerance.beamwidthDeg),
              frequency: formatNumber(tolerance.frequencyMhz, { maximumFractionDigits: 1 }),
            })
          : t(key(tolerance.reason === 'noDish' ? 'tolerance.noDish' : 'tolerance.noFrequency')),
      },
    ];

    const position: PointingRow[] = [];
    if (p.position.source === 'nominal') {
      position.push(
        { id: 'positionSource', label: t(key('rows.positionSource')), value: t(key('position.nominal')) },
        {
          id: 'nominalLongitude',
          label: t(key('rows.nominalLongitude')),
          value:
            p.position.nominalLongitudeDeg === null
              ? t(key('rows.none'))
              : t(key('position.longitudeValue'), { value: degrees(p.position.nominalLongitudeDeg) }),
        },
      );
    } else {
      position.push({ id: 'positionSource', label: t(key('rows.positionSource')), value: t(key('position.orbital')) });
      const { elements } = p.position;
      if (elements !== null) {
        position.push(
          { id: 'elementsNorad', label: t(key('rows.elementsNorad')), value: String(elements.noradId) },
          { id: 'elementsEpoch', label: t(key('rows.elementsEpoch')), value: orbit.time(elements.epoch) },
          { id: 'elementsAge', label: t(key('rows.elementsAge')), value: age(elements.ageSeconds, elements.ageState, elements.warnAfterDays) },
          { id: 'elementsSource', label: t(key('rows.elementsSource')), value: orbit.source(elements.source) },
          { id: 'elementsFetched', label: t(key('rows.elementsFetched')), value: orbit.time(elements.fetchedAt) },
        );
      }
    }

    const warnings: string[] = [];
    if (p.visibility.state === 'belowHorizon') warnings.push(t(key('warnings.belowHorizon')));
    if (p.visibility.state === 'belowMask') {
      warnings.push(t(key('warnings.belowMask'), { mask: formatNumber(p.visibility.maskDeg, { maximumFractionDigits: 1 }) }));
    }
    if (p.visibility.lowElevationWarning) {
      warnings.push(t(key('warnings.lowElevation'), { threshold: formatNumber(p.visibility.lowElevationThresholdDeg, { maximumFractionDigits: 1 }) }));
    }
    for (const code of p.warnings) {
      if (code === 'pointing.elements_old') {
        warnings.push(t(key('warnings.elementsOld'), { days: p.position.elements?.warnAfterDays ?? 0 }));
      } else {
        // A code this version does not know is shown as sent: nothing is hidden from the operator.
        warnings.push(code);
      }
    }

    const notes = [t(key('notes.calculated')), p.position.source === 'nominal' ? t(key('notes.nominal')) : t(key('notes.orbital'))];
    return { header, angles, tolerance: toleranceRows, position, warnings, notes };
  }

  return { build, degrees, km, one, visibility, orbit };
}

/** The summary as plain text: a title, then one `name: value` line per row. */
export function summaryText(
  title: string,
  texts: PointingTexts,
  labels: { readonly angles: string; readonly tolerance: string; readonly position: string; readonly warnings: string },
): string {
  const lines = (rows: readonly PointingRow[]) => rows.map((row) => `${row.label}: ${row.value}`);
  return [
    title,
    '',
    ...lines(texts.header),
    '',
    labels.angles,
    ...lines(texts.angles),
    '',
    labels.tolerance,
    ...lines(texts.tolerance),
    '',
    labels.position,
    ...lines(texts.position),
    '',
    ...(texts.warnings.length === 0 ? [] : [labels.warnings, ...texts.warnings.map((warning) => `- ${warning}`), '']),
    ...texts.notes,
  ].join('\n');
}
