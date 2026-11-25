// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { InheritedSources, PixelLocation, ProductCalibration, ProductPixel, SourcePixel } from '../../api/types';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { MISSING_VALUE } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { type PointerStore, usePointedPixel } from './pointerStore';
import { isKelvin, toCelsius, unitLabel, valueDigits, valueOfCount } from './pixelValue';
import { useInheritedText } from './useInheritedText';

/** What the readout needs from the API. */
export type PixelApi = Pick<ApiClient, 'getProductPixel'>;

/** The wait after the pointer stops before the pixel is asked for, in milliseconds. */
export const POINTER_SETTLE_MS = 120;

type Read =
  | { readonly status: 'idle' }
  | { readonly status: 'ready'; readonly pixel: ProductPixel }
  | { readonly status: 'unavailable' }
  | { readonly status: 'error' };

interface ReadoutProps {
  readonly id: string;
  readonly api: PixelApi;
  /** The calibration of a grayscale image; `null` for a colour version, whose pixel is a colour and has no value. */
  readonly calibration: ProductCalibration | null;
  /**
   * The image is a colour version. By default a missing calibration means one; a grayscale image with a navigation
   * but no calibration (task 245) passes `false`.
   */
  readonly colour?: boolean;
  /** Where the pointer is over the original image; `null` pixel when it is not over it. */
  readonly pointer: PointerStore;
  /** A derived version: the sources of its location and of its values (task 292); `null` or absent for an original. */
  readonly inherited?: InheritedSources | null;
}

/**
 * The physical value under the pointer (task 244): the position, the count of the original pixel
 * and its value in the unit of the product (also in °C for kelvin). The count is the transmitted
 * one, read from the original by the server; the value comes from the calibration table of the
 * product, so nothing is estimated here. A line that was not received is said so instead of being
 * shown as a measurement. Pointer only.
 *
 * For a colour version (task 251; `calibration` is `null`) it shows the colour of the pixel instead: a swatch, its
 * `#rrggbb` text, the red, green and blue samples and, for an image with transparency, the opacity. A colour is
 * not a measurement: there is no count and no value, and none is invented.
 *
 * For a georeferenced image (task 245) it adds the latitude and longitude of the centre of the pixel, from the
 * native navigation the server computes, or says the pixel is off the disk. An image without navigation shows no
 * location: none is guessed.
 *
 * For a derived version (task 292) the location is the one of the navigation it inherits from a source, and the value
 * is the count of the calibrated source (the infrared first) at the same place, with the source named: the pixel of the
 * version itself is a picture, not a measurement. A version that has no such source says why.
 */
export function PixelReadout({ id, api, calibration, colour = calibration === null, pointer, inherited = null }: ReadoutProps) {
  const { t, formatNumber } = useI18n();
  const inheritedText = useInheritedText();
  const valuesFrom = inherited?.valuesFrom;
  const navigationFrom = inherited?.navigationFrom;
  const point = usePointedPixel(pointer);
  const [read, setRead] = useState<Read>({ status: 'idle' });
  const x = point?.x ?? null;
  const y = point?.y ?? null;
  const { getProductPixel } = api;
  useEffect(() => {
    if (x === null || y === null) return undefined;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      getProductPixel(id, x, y, { signal: controller.signal }).then(
        (pixel) => {
          if (!controller.signal.aborted) setRead({ status: 'ready', pixel });
        },
        (error: unknown) => {
          if (controller.signal.aborted) return;
          setRead({ status: isApiClientError(error) && error.status === 422 ? 'unavailable' : 'error' });
        },
      );
    }, POINTER_SETTLE_MS);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [getProductPixel, id, x, y]);

  const shown = read.status === 'ready' ? read.pixel : null;
  const source = colour ? 'viewer.pixel.colourSource' : calibration === null ? null : 'viewer.pixel.source';
  return (
    <Card>
      <CardHeader title={t('viewer.pixel.title')} level={2} />
      <CardBody>
        {read.status === 'unavailable' ? (
          <p className="pixel-note">{t('viewer.pixel.unavailable')}</p>
        ) : read.status === 'error' ? (
          <p className="pixel-note" role="status">
            {t('viewer.pixel.error')}
          </p>
        ) : shown === null ? (
          <p className="pixel-note">{t('viewer.pixel.hint')}</p>
        ) : (
          <dl className="pixel-readout">
            <div className="pixel-row">
              <dt>{t('viewer.pixel.position')}</dt>
              <dd className="pixel-value">{t('viewer.pixel.positionValue', { x: formatNumber(shown.x), y: formatNumber(shown.y) })}</dd>
            </div>
            {shown.color !== undefined ? (
              <ColourRows pixel={shown} color={shown.color} />
            ) : (
              calibration !== null && <CountRows count={shown.count} received={shown.received} calibration={calibration} />
            )}
            {valuesFrom !== undefined && shown.source !== undefined && (
              <SourceRows pixel={shown.source} name={inheritedText.source(shown.source)} calibration={valuesFrom.calibration} />
            )}
            {shown.location !== undefined && <LocationRows location={shown.location} />}
          </dl>
        )}
        {source !== null && <p className="pixel-source">{t(source)}</p>}
        {valuesFrom !== undefined && (
          <p className="pixel-source">{t('viewer.pixel.inheritedSource', { source: inheritedText.source(valuesFrom) })}</p>
        )}
        {inherited !== null && valuesFrom === undefined && inherited.valuesReason !== undefined && (
          <p className="pixel-note">{t('viewer.pixel.noInheritedValue', { reason: inheritedText.reason(inherited.valuesReason) })}</p>
        )}
        {shown?.location !== undefined && (
          <p className="pixel-source">
            {navigationFrom === undefined
              ? t('viewer.pixel.locationSource')
              : t('viewer.pixel.inheritedLocationSource', { source: inheritedText.source(navigationFrom) })}
          </p>
        )}
      </CardBody>
    </Card>
  );
}

/** Decimal places of a latitude or longitude: 0.001° is about 110 m, finer than a 2 km pixel needs. */
const DEGREE_DIGITS = 3;

/** The rows of the ground point of a pixel: latitude and longitude with their hemisphere, or off the disk. */
function LocationRows({ location }: { readonly location: PixelLocation }) {
  const { t, formatNumber } = useI18n();
  if (!location.onDisk) {
    return (
      <div className="pixel-row">
        <dt>{t('viewer.pixel.latitude')}</dt>
        <dd className="pixel-value">
          <span>{t('viewer.pixel.offDisk')}</span>
        </dd>
      </div>
    );
  }
  const degrees = (value: number, positive: 'north' | 'east', negative: 'south' | 'west') =>
    t('viewer.pixel.degrees', {
      value: formatNumber(Math.abs(value), { minimumFractionDigits: DEGREE_DIGITS, maximumFractionDigits: DEGREE_DIGITS }),
      hemisphere: t(`viewer.pixel.hemisphere.${value < 0 ? negative : positive}`),
    });
  return (
    <>
      <div className="pixel-row">
        <dt>{t('viewer.pixel.latitude')}</dt>
        <dd className="pixel-value">{degrees(location.latitude, 'north', 'south')}</dd>
      </div>
      <div className="pixel-row">
        <dt>{t('viewer.pixel.longitude')}</dt>
        <dd className="pixel-value">{degrees(location.longitude, 'east', 'west')}</dd>
      </div>
    </>
  );
}

/** The two digits of a sample in hexadecimal. */
const hex = (sample: number): string => sample.toString(16).padStart(2, '0');

/** The rows of a colour pixel: the swatch with its `#rrggbb` text, the samples and, with 4 channels, the opacity. */
function ColourRows({ pixel, color }: { readonly pixel: ProductPixel; readonly color: readonly number[] }) {
  const { t, formatNumber } = useI18n();
  const [red = 0, green = 0, blue = 0, alpha] = color;
  const text = `#${hex(red)}${hex(green)}${hex(blue)}`;
  const shown = alpha === undefined ? `rgb(${String(red)} ${String(green)} ${String(blue)})` : `rgb(${String(red)} ${String(green)} ${String(blue)} / ${String(alpha / 255)})`;
  return (
    <>
      <div className="pixel-row">
        <dt>{t('viewer.pixel.colour')}</dt>
        <dd className="pixel-value pixel-colour">
          {pixel.received ? (
            <>
              <span className="pixel-swatch" role="img" aria-label={t('viewer.pixel.swatch')}>
                <span className="pixel-swatch-colour" style={{ backgroundColor: shown }} />
              </span>
              <span>{text}</span>
            </>
          ) : (
            <span>{t('viewer.pixel.notReceived')}</span>
          )}
        </dd>
      </div>
      {pixel.received && (
        <div className="pixel-row">
          <dt>{t('viewer.pixel.rgb')}</dt>
          <dd className="pixel-value">{t('viewer.pixel.rgbValue', { r: formatNumber(red), g: formatNumber(green), b: formatNumber(blue) })}</dd>
        </div>
      )}
      {pixel.received && alpha !== undefined && (
        <div className="pixel-row">
          <dt>{t('viewer.pixel.alpha')}</dt>
          <dd className="pixel-value">
            {t('viewer.pixel.alphaValue', {
              alpha: formatNumber(alpha),
              percent: formatNumber(alpha / 255, { style: 'percent', maximumFractionDigits: 0 }),
            })}
          </dd>
        </div>
      )}
    </>
  );
}

/**
 * The rows of the source pixel of a derived version (task 292): which pixel of which source, then its count and value
 * as for a grayscale image.
 */
function SourceRows({
  pixel,
  name,
  calibration,
}: {
  readonly pixel: SourcePixel;
  readonly name: string;
  readonly calibration: ProductCalibration;
}) {
  const { t, formatNumber } = useI18n();
  return (
    <>
      <div className="pixel-row">
        <dt>{t('viewer.pixel.sourcePixel')}</dt>
        <dd className="pixel-value">
          {t('viewer.pixel.sourcePixelValue', { source: name, x: formatNumber(pixel.x), y: formatNumber(pixel.y) })}
        </dd>
      </div>
      <CountRows count={pixel.count} received={pixel.received} calibration={calibration} />
    </>
  );
}

/** The rows of a grayscale pixel: its count and its value in the unit of the product, with the kelvin also in °C. */
function CountRows({
  count,
  received,
  calibration,
}: {
  readonly count: number;
  readonly received: boolean;
  readonly calibration: ProductCalibration;
}) {
  const { t, formatNumber } = useI18n();
  const digits = valueDigits(calibration);
  const number = (value: number, fraction: number) =>
    formatNumber(value, { minimumFractionDigits: fraction, maximumFractionDigits: fraction });
  const quantity =
    calibration.quantity === 'other'
      ? calibration.name === ''
        ? t('viewer.pixel.value')
        : calibration.name
      : t(`viewer.pixel.quantity.${calibration.quantity}`);
  const value = valueOfCount(calibration, count);
  const unit = unitLabel(calibration);
  return (
    <>
      <div className="pixel-row">
        <dt>{t('viewer.pixel.count')}</dt>
        <dd className="pixel-value">{formatNumber(count)}</dd>
      </div>
      <div className="pixel-row">
        <dt>{quantity}</dt>
        <dd className="pixel-value">
          {!received ? (
            <span>{t('viewer.pixel.notReceived')}</span>
          ) : value === null ? (
            <span role="img" aria-label={t('viewer.pixel.noValue')}>
              {MISSING_VALUE}
            </span>
          ) : (
            <span>{unit === '' ? number(value, digits) : `${number(value, digits)} ${unit}`}</span>
          )}
        </dd>
      </div>
      {received && value !== null && isKelvin(calibration) && (
        <div className="pixel-row">
          <dt>{t('viewer.pixel.celsius')}</dt>
          <dd className="pixel-value">{`${number(toCelsius(value), digits)} ${t('viewer.pixel.celsiusUnit')}`}</dd>
        </div>
      )}
    </>
  );
}
