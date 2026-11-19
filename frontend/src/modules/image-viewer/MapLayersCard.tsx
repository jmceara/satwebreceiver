// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import { GRID_STEPS, MAP_LAYERS } from '../../api/overlay';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { AdvancedOnly } from '../../shared/interfaceMode';
import { reasonKey, toggleLayer, type MapSelection } from './mapLayers';
import type { MapOverlayState } from './useMapOverlay';

export interface MapLayersCardProps {
  readonly selection: MapSelection;
  readonly onChange: (selection: MapSelection) => void;
  readonly state: MapOverlayState;
  /** The product is an enhanced version: it has no navigation of its own, so no request is made. */
  readonly derived: boolean;
  readonly onRetry: () => void;
}

/** Why nothing can be drawn, in the language of the interface; a reason it does not know is shown as the server wrote it. */
function useUnavailableText(state: MapOverlayState, derived: boolean): string | null {
  const { t } = useI18n();
  if (derived) return t('viewer.map.reason.derived');
  if (state.status !== 'ready' || state.overlay.georeferenced) return null;
  const key = reasonKey(state.overlay.reason);
  return key === null ? t('viewer.map.reason.other', { reason: state.overlay.reason }) : t(key);
}

/**
 * The map layers of the viewer (task 246): country borders (with coastlines and lakes), state and province lines and a
 * latitude/longitude graticule, drawn as vectors over the picture in its own projection. Off by default; the picture is
 * never changed. An image the server cannot project says why, with the switches off, and nothing is drawn.
 */
export function MapLayersCard({ selection, onChange, state, derived, onRetry }: MapLayersCardProps) {
  const { t } = useI18n();
  const stepId = useId();
  const unavailable = useUnavailableText(state, derived);
  const anyOn = selection.layers.length > 0 && unavailable === null;
  const credit = state.status === 'ready' && state.overlay.georeferenced ? state.overlay.credit : t('viewer.map.creditDefault');
  return (
    <Card>
      <CardHeader title={t('viewer.map.title')} level={2} subtitle={t('viewer.map.subtitle')} />
      <CardBody>
        <div className="map-layers">
          {unavailable !== null && (
            <Alert tone="info" title={t('viewer.map.unavailableTitle')}>
              <p>{unavailable}</p>
            </Alert>
          )}
          <div className="map-switches" role="group" aria-label={t('viewer.map.group')}>
            {MAP_LAYERS.map((layer) => (
              <Switch
                key={layer}
                label={t(`viewer.map.layer.${layer}`)}
                help={t(`viewer.map.layerHelp.${layer}`)}
                checked={unavailable === null && selection.layers.includes(layer)}
                disabled={unavailable !== null}
                onChange={(event) => {
                  onChange(toggleLayer(selection, layer, event.currentTarget.checked));
                }}
              />
            ))}
          </div>
          <AdvancedOnly panel="mapGridStep" hint={t('viewer.map.stepHint')}>
            <div className="map-step">
              <label className="map-step-label" htmlFor={stepId}>
                {t('viewer.map.step')}
              </label>
              <Select
                id={stepId}
                value={String(selection.gridStep)}
                disabled={unavailable !== null}
                onChange={(event) => {
                  onChange({ ...selection, gridStep: Number(event.currentTarget.value) });
                }}
              >
                {GRID_STEPS.map((step) => (
                  <option key={step} value={String(step)}>
                    {t('viewer.map.stepValue', { degrees: step })}
                  </option>
                ))}
              </Select>
            </div>
          </AdvancedOnly>
          {state.status === 'loading' && (
            <p className="map-note" role="status">
              {t('viewer.map.loading')}
            </p>
          )}
          {state.status === 'error' && <ErrorBlock error={state.error} onRetry={onRetry} />}
          {anyOn && <p className="map-credit">{t('viewer.map.credit', { credit })}</p>}
          <p className="map-note">{t('viewer.map.note')}</p>
        </div>
      </CardBody>
    </Card>
  );
}
