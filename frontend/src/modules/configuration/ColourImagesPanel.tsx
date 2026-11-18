// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { api as applicationApi, socket as applicationSocket } from '../../api';
import { Alert } from '../../components/Alert';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Badge } from '../../components/Badge';
import { useI18n } from '../../i18n/useI18n';
import { useMonitor, type MonitorServices } from '../dashboard/useMonitor';
import { ENHANCEMENT_PATH } from '../image-enhancement/address';

/** One instance for the application: a new one at each render would resubscribe forever. */
const APPLICATION_MONITOR: MonitorServices = { api: applicationApi, socket: applicationSocket };

/** The counters of the runner, by the measurement that carries each one, in display order. */
export const COLOUR_COUNTERS = [
  { name: 'images.colour.waiting', label: 'colourImages.counter.waiting' },
  { name: 'images.colour.done', label: 'colourImages.counter.done' },
  { name: 'images.colour.skipped', label: 'colourImages.counter.skipped' },
  { name: 'images.colour.given_up', label: 'colourImages.counter.givenUp' },
  { name: 'images.colour.failed', label: 'colourImages.counter.failed' },
  { name: 'images.colour.dropped', label: 'colourImages.counter.dropped' },
] as const;

const REGION_KEYS = [
  ['colourRegionFd', 'FD'],
  ['colourRegionM1', 'M1'],
  ['colourRegionM2', 'M2'],
] as const;

/** The `images` object of the settings; `undefined` members when the server did not send them. */
function imagesOf(settings: Record<string, unknown>): Record<string, unknown> {
  const images = settings['images'];
  return typeof images === 'object' && images !== null ? (images as Record<string, unknown>) : {};
}

/**
 * The easy mode of the colour images (task 252) under Configuration → Images: what is on, what is
 * produced, what it is not (no map borders yet, a picture and not a measurement), and the counters
 * of the runner as the monitoring measures them. A counter the monitor does not provide says so;
 * nothing is shown as produced before it is. The switches themselves are the fields of the form.
 */
export function ColourImagesPanel({
  settings,
  monitor = APPLICATION_MONITOR,
}: {
  readonly settings: Record<string, unknown>;
  readonly monitor?: MonitorServices | undefined;
}) {
  const { t, formatNumber } = useI18n();
  const state = useMonitor(monitor);
  const images = imagesOf(settings);
  const falseColour = images['colourFalseColour'] === true;
  const infrared = images['colourInfrared'] === true;
  const regions = REGION_KEYS.filter(([key]) => images[key] !== false).map(([, name]) => name);
  const on = falseColour || infrared;

  return (
    <section className="dashboard-block" aria-labelledby="colour-images-title">
      <h3 id="colour-images-title">{t('colourImages.title')}</h3>
      <p>{t('colourImages.intro')}</p>
      <p role="status" data-testid="colour-images-state">
        <Badge tone={on ? 'success' : undefined}>{on ? t('colourImages.badgeOn') : t('colourImages.badgeOff')}</Badge>{' '}
        {on
          ? t('colourImages.on', {
              products: [
                falseColour ? t('colourImages.falseColour') : null,
                infrared ? t('colourImages.infrared') : null,
              ]
                .filter((name) => name !== null)
                .join(', '),
              regions: regions.length > 0 ? regions.join(', ') : t('colourImages.noRegion'),
            })
          : t('colourImages.off')}
      </p>
      <ul>
        <li>{t('colourImages.falseColourText')}</li>
        <li>{t('colourImages.infraredText')}</li>
      </ul>
      <Alert tone="info">{t('colourImages.bordersNotDrawn')}</Alert>
      <p>{t('colourImages.format')}</p>
      <p>{t('colourImages.credit')}</p>

      <h4>{t('colourImages.counters')}</h4>
      {state.status === 'loading' ? (
        <LoadingIndicator />
      ) : state.status === 'error' ? (
        <ErrorBlock error={state.error} onRetry={state.reload} />
      ) : (
        <dl className="key-values" data-testid="colour-images-counters">
          {COLOUR_COUNTERS.map(({ name, label }) => {
            const measurement = state.measurement(name);
            const value = measurement?.value;
            return (
              <div key={name}>
                <dt>{t(label)}</dt>
                <dd>
                  {typeof value === 'number' && measurement?.provenance !== 'unavailable'
                    ? formatNumber(value)
                    : t('colourImages.unavailable')}
                </dd>
              </div>
            );
          })}
        </dl>
      )}
      <p>
        <Link to={ENHANCEMENT_PATH}>{t('colourImages.manual')}</Link>
      </p>
    </section>
  );
}
