// SPDX-License-Identifier: GPL-3.0-or-later

import { Crosshair, Trash2, X } from 'lucide-react';
import { useCallback, useEffect, useState, type RefObject } from 'react';

import { binLevelDb, type SpectrumFrame } from '../../api/spectrumFrame';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import {
  levelAt,
  markerDelta,
  moveByBins,
  moveMarker,
  parseStoredMarkers,
  peakForMarker,
  placeMarker,
  removeMarker,
  snapFrequency,
  type Marker,
  type MarkerId,
  type NamedMarker,
} from './markers';
import { SEPARATION_FRACTION, THRESHOLD_DB } from './PeakHoldCard';

const STORAGE_KEY = 'swr.spectrum.markers';
const REFRESH_MS = 250;

function loadMarkers(): Marker[] {
  try {
    return parseStoredMarkers(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return [];
  }
}

function saveMarkers(markers: readonly Marker[]): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(markers));
  } catch {
    // Storage is a convenience only.
  }
}

export interface MarkerControls {
  readonly markers: readonly Marker[];
  readonly snap: (hertz: number) => number;
  readonly place: (hertz: number) => void;
  readonly move: (id: MarkerId, hertz: number) => void;
  readonly step: (id: MarkerId, bins: number) => void;
  readonly remove: (id: MarkerId) => void;
  readonly clear: () => void;
  /** Moves a marker to a peak of the latest frame; `false` when none stands out. */
  readonly toPeak: (id: MarkerId, direction: -1 | 0 | 1) => boolean;
}

/** The markers shared by the spectrum and the waterfall, kept in this browser only. */
export function useMarkers(frameRef: RefObject<SpectrumFrame | null>): MarkerControls {
  const [markers, setMarkers] = useState<readonly Marker[]>(loadMarkers);
  const update = useCallback((next: readonly Marker[]) => {
    setMarkers(next);
    saveMarkers(next);
  }, []);
  const snap = useCallback((hertz: number) => snapFrequency(frameRef.current, hertz), [frameRef]);
  return {
    markers,
    snap,
    place: (hertz) => {
      update(placeMarker(markers, snap(hertz)));
    },
    move: (id, hertz) => {
      update(moveMarker(markers, id, snap(hertz)));
    },
    step: (id, bins) => {
      const frame = frameRef.current;
      const marker = markers.find((entry) => entry.id === id);
      if (frame === null || marker === undefined) return;
      update(moveMarker(markers, id, moveByBins(frame, marker.frequencyHz, bins)));
    },
    remove: (id) => {
      update(removeMarker(markers, id));
    },
    clear: () => {
      update([]);
    },
    toPeak: (id, direction) => {
      const frame = frameRef.current;
      const marker = markers.find((entry) => entry.id === id);
      if (frame === null || marker === undefined) return false;
      const levels = Array.from(frame.bins, (value) => binLevelDb(frame, value));
      const separation = Math.max(2, Math.round(levels.length * SEPARATION_FRACTION));
      const peak = peakForMarker(levels, frame, marker.frequencyHz, direction, { minSeparationBins: separation, thresholdDb: THRESHOLD_DB });
      if (peak === null) return false;
      update(moveMarker(markers, id, peak.frequencyHz));
      return true;
    },
  };
}

interface Row {
  readonly marker: Marker;
  readonly levelDb: number | null;
}

interface MarkersCardProps {
  readonly controls: MarkerControls;
  readonly frameRef: RefObject<SpectrumFrame | null>;
  /** Named markers of the selected satellite profile; none hides the profile section. */
  readonly named: readonly NamedMarker[];
  /** Center of the window shown, where "place at center" puts a marker. */
  readonly centerHz: number | null;
}

/** Readout of the markers (frequency, level, delta), marker to peak, and the profile markers. */
export function MarkersCard({ controls, frameRef, named, centerHz }: MarkersCardProps) {
  const { t, formatNumber } = useI18n();
  const { markers } = controls;
  const [levels, setLevels] = useState<Record<string, number | null>>({});
  const [namedLevels, setNamedLevels] = useState<Record<string, number | null>>({});
  const [noPeak, setNoPeak] = useState(false);

  useEffect(() => {
    const refresh = () => {
      const frame = frameRef.current;
      const next: Record<string, number | null> = {};
      for (const marker of markers) next[marker.id] = frame === null ? null : levelAt(frame, marker.frequencyHz);
      setLevels(next);
      const nextNamed: Record<string, number | null> = {};
      for (const marker of named) nextNamed[marker.name] = frame === null ? null : levelAt(frame, marker.frequencyHz);
      setNamedLevels(nextNamed);
    };
    refresh();
    const timer = setInterval(refresh, REFRESH_MS);
    return () => {
      clearInterval(timer);
    };
  }, [frameRef, markers, named]);

  const mhz = (hertz: number) =>
    t('spectrum.units.mhz', { value: formatNumber(hertz / 1e6, { minimumFractionDigits: 6, maximumFractionDigits: 6 }) });
  const level = (value: number | null | undefined, signed = false) =>
    value === null || value === undefined
      ? t('spectrum.markers.outside')
      : t('spectrum.units.dbfs', {
          value: formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1, signDisplay: signed ? 'exceptZero' : 'auto' }),
        });
  const rows: Row[] = markers.map((marker) => ({ marker, levelDb: levels[marker.id] ?? null }));
  const a = rows.find((row) => row.marker.id === 'A');
  const b = rows.find((row) => row.marker.id === 'B');
  const delta =
    a !== undefined && b !== undefined
      ? markerDelta({ frequencyHz: a.marker.frequencyHz, levelDb: a.levelDb }, { frequencyHz: b.marker.frequencyHz, levelDb: b.levelDb })
      : null;
  const goTo = (id: MarkerId, direction: -1 | 0 | 1) => {
    setNoPeak(!controls.toPeak(id, direction));
  };

  return (
    <Card>
      <CardHeader
        title={t('spectrum.markers.title')}
        actions={
          <Button disabled={markers.length === 0} onClick={controls.clear}>
            <Icon icon={Trash2} />
            {t('spectrum.markers.clear')}
          </Button>
        }
      />
      <CardBody>
        <div className="spectrum-controls">
          <p className="spectrum-note">{t('spectrum.markers.help')}</p>
          <div className="marker-actions">
            <Button
              disabled={markers.length >= 2 || centerHz === null}
              onClick={() => {
                if (centerHz !== null) controls.place(centerHz);
              }}
            >
              <Icon icon={Crosshair} />
              {t('spectrum.markers.addCenter')}
            </Button>
          </div>
          {markers.length === 0 && <p className="spectrum-note">{t('spectrum.markers.none')}</p>}
          {markers.length > 0 && (
            <table className="spectrum-peaks marker-table">
              <caption>{t('spectrum.markers.title')}</caption>
              <thead>
                <tr>
                  <th scope="col">{t('spectrum.markers.marker')}</th>
                  <th scope="col">{t('spectrum.markers.frequency')}</th>
                  <th scope="col">{t('spectrum.markers.level')}</th>
                  <th scope="col">
                    <span className="visually-hidden">{t('spectrum.peak.title')}</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.map(({ marker, levelDb }) => (
                  <tr key={marker.id}>
                    <th scope="row">{marker.id}</th>
                    <td>{mhz(marker.frequencyHz)}</td>
                    <td>{level(levelDb)}</td>
                    <td className="marker-buttons">
                      <div className="marker-actions">
                        <Button
                          onClick={() => {
                            goTo(marker.id, -1);
                          }}
                          aria-label={t('spectrum.markers.previousPeak', { id: marker.id })}
                        >
                          {'<'}
                        </Button>
                        <Button
                          onClick={() => {
                            goTo(marker.id, 0);
                          }}
                          aria-label={t('spectrum.markers.strongestPeak', { id: marker.id })}
                        >
                          {t('spectrum.peak.title')}
                        </Button>
                        <Button
                          onClick={() => {
                            goTo(marker.id, 1);
                          }}
                          aria-label={t('spectrum.markers.nextPeak', { id: marker.id })}
                        >
                          {'>'}
                        </Button>
                        <Button
                          onClick={() => {
                            controls.remove(marker.id);
                          }}
                          aria-label={t('spectrum.markers.remove', { id: marker.id })}
                        >
                          <Icon icon={X} />
                        </Button>
                      </div>
                    </td>
                  </tr>
                ))}
                {delta !== null && (
                  <tr>
                    <th scope="row">{t('spectrum.markers.delta')}</th>
                    <td>
                      {t('spectrum.units.khz', {
                        value: formatNumber(delta.frequencyHz / 1e3, { minimumFractionDigits: 3, maximumFractionDigits: 3, signDisplay: 'exceptZero' }),
                      })}
                    </td>
                    <td>
                      {delta.levelDb === null
                        ? t('spectrum.markers.outside')
                        : t('spectrum.units.db', {
                            value: formatNumber(delta.levelDb, { minimumFractionDigits: 1, maximumFractionDigits: 1, signDisplay: 'exceptZero' }),
                          })}
                    </td>
                    <td className="marker-buttons" />
                  </tr>
                )}
              </tbody>
            </table>
          )}
          {noPeak && <Alert tone="attention">{t('spectrum.markers.noPeak')}</Alert>}
          {named.length > 0 && (
            <table className="spectrum-peaks">
              <caption>
                {t('spectrum.markers.profileTitle')}. {t('spectrum.markers.profileHelp')}
              </caption>
              <tbody>
                {named.map((marker) => (
                  <tr key={marker.name}>
                    <th scope="row">{marker.name}</th>
                    <td>{mhz(marker.frequencyHz)}</td>
                    <td>{level(namedLevels[marker.name])}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
