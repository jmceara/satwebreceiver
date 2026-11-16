// SPDX-License-Identifier: GPL-3.0-or-later

import { Badge } from '../../components/Badge';
import { Value } from '../../components/Value';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { type DescribedChannel, localized } from './catalogSearch';

/** The category of a channel written for the person; a category the interface does not know is shown as the catalog wrote it. */
const CATEGORY_KEYS: Readonly<Record<string, TranslationKey>> = {
  visible: 'productCatalog.category.visible',
  'near-infrared': 'productCatalog.category.nearInfrared',
  infrared: 'productCatalog.category.infrared',
  'water-vapor': 'productCatalog.category.waterVapor',
};

/** The label of a category. */
export function useCategoryLabel(): (category: string) => string {
  const { t } = useI18n();
  return (category) => {
    const key = CATEGORY_KEYS[category];
    return key === undefined ? category : t(key);
  };
}

/**
 * Everything the catalog says about one channel: its name, wavelength, what it shows and is used for,
 * the transmissions that carry it, and where the description comes from and when it was verified. The
 * texts are the catalog's, in the active language (English when it has none). Used by the Product
 * Catalog, the gallery and the viewer.
 */
export function ChannelInfo({ channel }: { readonly channel: DescribedChannel }) {
  const { t, language, formatNumber } = useI18n();
  const category = useCategoryLabel();
  return (
    <dl className="channel-info">
      <div>
        <dt>{t('productCatalog.info.name')}</dt>
        <dd>{`${String(channel.number)} · ${localized(channel.shortName, language)}`}</dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.wavelength')}</dt>
        <dd>
          <Value
            value={formatNumber(channel.wavelengthMicrometers, {
              maximumFractionDigits: 3,
            })}
            unit="µm"
          />{' '}
          <Badge dot={false}>{category(channel.category)}</Badge>
        </dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.shows')}</dt>
        <dd>{localized(channel.shows, language)}</dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.uses')}</dt>
        <dd>{localized(channel.uses, language)}</dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.transmissions')}</dt>
        <dd className="value">{channel.transmissions.join(', ')}</dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.source')}</dt>
        <dd>{channel.source}</dd>
      </div>
      <div>
        <dt>{t('productCatalog.info.verified')}</dt>
        <dd className="value">{channel.verifiedOn}</dd>
      </div>
    </dl>
  );
}
