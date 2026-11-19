// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import type { CatalogChannel, CatalogKind } from '../../api/types';
import { Badge } from '../../components/Badge';
import { StateBadge } from '../../components/StateBadge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ENHANCED_TYPE } from '../../components/productType';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { localized } from './catalogSearch';
import { ChannelInfo, useCategoryLabel } from './ChannelInfo';

const GALLERY_PATH = '/image-gallery';

/** The gallery address for a satellite and a channel or a product type (the parameters of the gallery, task 092). */
export function galleryLink(
  satellite: string,
  filter: { readonly channel: string } | { readonly type: string },
): string {
  const params = new URLSearchParams({ satellite, ...filter });
  return `${GALLERY_PATH}?${params.toString()}`;
}

/** The gallery address of the outputs of some rules of automatic enhanced products (task 249). */
export function ruleGalleryLink(satellite: string, rules: readonly string[]): string {
  const params = new URLSearchParams({ satellite });
  for (const rule of rules) params.append('rule', rule);
  return `${GALLERY_PATH}?${params.toString()}`;
}

/** What the station does about the false colour of a satellite (task 249). */
export interface FalseColourInfo {
  /** The master switch is on and a false colour rule that can run is on. */
  readonly enabled: boolean;
  /** The rules whose outputs are false colour. */
  readonly rules: readonly string[];
  /** The false colour images of the satellite in the index. */
  readonly count: number;
}

function Latest({ latest }: { readonly latest: string | null }) {
  const { t, formatDateTime } = useI18n();
  return (
    <div className="catalog-fact">
      <dt>{t('productCatalog.latest')}</dt>
      <dd>
        {latest === null ? (
          <Value value={null} />
        ) : (
          <time className="value" dateTime={latest}>
            {formatDateTime(new Date(latest), 'utc')}
          </time>
        )}
      </dd>
    </div>
  );
}

function Count({ count }: { readonly count: number }) {
  const { t, formatNumber } = useI18n();
  return (
    <div className="catalog-fact">
      <dt>{t('productCatalog.count')}</dt>
      <dd className="value">{formatNumber(count)}</dd>
    </div>
  );
}

/** One channel of a satellite: what it shows, how many images exist, when the last one arrived. */
export function ChannelCard({ satellite, channel }: { readonly satellite: string; readonly channel: CatalogChannel }) {
  const { t, language, formatNumber } = useI18n();
  const category = useCategoryLabel();
  const link = channel.count > 0 && (
    <Link className="catalog-link" to={galleryLink(satellite, { channel: channel.id })}>
      {t('productCatalog.openInGallery')}
    </Link>
  );
  if (!channel.described) {
    return (
      <li className="catalog-item">
        <Card>
          <CardHeader
            title={<span className="value">{t('productCatalog.channelRaw', { id: channel.id })}</span>}
            subtitle={t('productCatalog.notDescribed')}
            level={3}
          />
          <CardBody>
            <dl className="catalog-facts">
              <Count count={channel.count} />
              <Latest latest={channel.latest} />
            </dl>
            {link}
          </CardBody>
        </Card>
      </li>
    );
  }
  return (
    <li className="catalog-item">
      <Card>
        <CardHeader
          title={`${String(channel.number)} · ${localized(channel.shortName, language)}`}
          subtitle={
            <>
              <Value
                value={formatNumber(channel.wavelengthMicrometers, {
                  maximumFractionDigits: 3,
                })}
                unit="µm"
              />{' '}
              <Badge dot={false}>{category(channel.category)}</Badge>
            </>
          }
          level={3}
        />
        <CardBody>
          <p className="catalog-shows">{localized(channel.shows, language)}</p>
          {!channel.carriedByActiveTransmission && (
            <Badge tone="attention">{t('productCatalog.notInTransmission')}</Badge>
          )}
          <dl className="catalog-facts">
            <Count count={channel.count} />
            <Latest latest={channel.latest} />
          </dl>
          {link}
          <details className="catalog-details">
            <summary>{t('productCatalog.details')}</summary>
            <ChannelInfo channel={channel} />
          </details>
        </CardBody>
      </Card>
    </li>
  );
}

/**
 * The colour (false colour, FC) product: composed from channels 02 and 13. It is `Not Implemented`
 * until the satellite has an enhanced version in the index (the easy mode of task 252 makes them by
 * itself, Image Enhancement by hand); then it says how many there are and links to them. It never
 * claims images that do not exist.
 */
export function ColourProductCard({
  satellite,
  enhanced,
  falseColour,
}: {
  readonly satellite: string;
  /** The `enhanced` product kind of the satellite, when the index has one. */
  readonly enhanced?: CatalogKind | undefined;
  /** What the rules of automatic enhanced products do about it; `null` or absent while it is not known. */
  readonly falseColour?: FalseColourInfo | null | undefined;
}) {
  const { t, formatNumber } = useI18n();
  const known = falseColour !== null && falseColour !== undefined;
  const made = known ? falseColour.count > 0 : enhanced !== undefined && enhanced.count > 0;
  // The false colour exists since task 252; it runs when its rule is on (task 249).
  const state = known && falseColour.enabled ? 'Running' : 'Available';
  return (
    <li className="catalog-item">
      <Card>
        <CardHeader title={t('productCatalog.colourFcName')} subtitle={<span className="value">{t('productCatalog.colourFcCode')}</span>} level={3} />
        <CardBody>
          <p className="catalog-shows">{t('productCatalog.colourFcText')}</p>
          <dl className="catalog-facts">
            <div className="catalog-fact">
              <dt>{t('productCatalog.colourFcSources')}</dt>
              <dd className="value">{t('productCatalog.colourFcChannels')}</dd>
            </div>
            {made && known && (
              <div className="catalog-fact">
                <dt>{t('productCatalog.colourFcMadeLabel')}</dt>
                <dd className="value">
                  <Link className="catalog-link" to={ruleGalleryLink(satellite, falseColour.rules)}>
                    {t('productCatalog.colourFcImages', { count: formatNumber(falseColour.count) })}
                  </Link>
                </dd>
              </div>
            )}
            {made && !known && enhanced !== undefined && (
              <div className="catalog-fact">
                <dt>{t('productCatalog.colourFcMadeLabel')}</dt>
                <dd className="value">
                  <Link className="catalog-link" to={galleryLink(satellite, { type: enhanced.id })}>
                    {t('productCatalog.colourFcMade', { count: formatNumber(enhanced.count) })}
                  </Link>
                </dd>
              </div>
            )}
          </dl>
          <p className="field-help">{known && falseColour.enabled ? t('productCatalog.colourFcOn') : t('productCatalog.colourFcOff')}</p>
          <StateBadge state={state} />
        </CardBody>
      </Card>
    </li>
  );
}

/** One product kind of a satellite. */
export function KindCard({ satellite, kind }: { readonly satellite: string; readonly kind: CatalogKind }) {
  const { t, language, formatNumber } = useI18n();
  const link = kind.count > 0 && (
    <Link className="catalog-link" to={galleryLink(satellite, { type: kind.id })}>
      {t('productCatalog.openInGallery')}
    </Link>
  );
  return (
    <li className="catalog-item">
      <Card>
        <CardHeader
          title={kind.described ? localized(kind.name, language) : kind.id === ENHANCED_TYPE ? t('productCatalog.enhancedTitle') : t('productCatalog.kindRaw', { id: kind.id })}
          subtitle={kind.described ? <span className="value">{kind.id}</span> : kind.id === ENHANCED_TYPE ? t('productCatalog.enhancedNote') : t('productCatalog.notDescribed')}
          level={3}
        />
        <CardBody>
          {kind.described && <p className="catalog-shows">{localized(kind.description, language)}</p>}
          <dl className="catalog-facts">
            <Count count={kind.count} />
            <Latest latest={kind.latest} />
            {kind.described && (
              <div className="catalog-fact">
                <dt>{t('productCatalog.repeat')}</dt>
                <dd className="value">
                  {kind.nominalRepeatMinutes === null
                    ? t('productCatalog.repeatVariable')
                    : t('productCatalog.repeatMinutes', {
                        minutes: formatNumber(kind.nominalRepeatMinutes),
                      })}
                </dd>
              </div>
            )}
            {kind.described && kind.virtualChannels.length > 0 && (
              <div className="catalog-fact">
                <dt>{t('productCatalog.virtualChannels')}</dt>
                <dd className="value">{kind.virtualChannels.join(', ')}</dd>
              </div>
            )}
          </dl>
          {link}
        </CardBody>
      </Card>
    </li>
  );
}
