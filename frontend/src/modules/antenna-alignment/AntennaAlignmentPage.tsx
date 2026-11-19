// SPDX-License-Identifier: GPL-3.0-or-later

import { Compass, Crosshair, MapPin, Radio, Wand } from 'lucide-react';
import { useState } from 'react';

import { api } from '../../api';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { StateBadge } from '../../components/StateBadge';
import { TabPanel } from '../../components/TabPanel';
import { Tabs, type TabItem } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { StationPage, type LocationService, type StationApi } from './StationPage';

const ID_PREFIX = 'antenna-alignment';

/** The pages of later tasks: each says it is not delivered and simulates nothing. */
const LATER_PAGES = [
  { id: 'antenna', icon: Radio },
  { id: 'pointing', icon: Crosshair },
  { id: 'signal', icon: Compass },
  { id: 'assistant', icon: Wand },
] as const;

/** The Antenna Alignment module: the Station page (task 107) and the pages that follow. */
export function AntennaAlignmentPage({
  services = api,
  location,
}: {
  readonly services?: StationApi;
  readonly location?: LocationService | null;
}) {
  const { t } = useI18n();
  const [selected, setSelected] = useState('station');
  const items: TabItem[] = [
    { id: 'station', label: t('antennaAlignment.tabs.station'), icon: MapPin },
    ...LATER_PAGES.map(({ id, icon }) => ({ id, label: t(`antennaAlignment.tabs.${id}`), icon })),
  ];
  return (
    <>
      <PageHeader title={t('modules.antennaAlignment')} />
      <Tabs label={t('antennaAlignment.tabsLabel')} idPrefix={ID_PREFIX} items={items} selected={selected} onSelect={setSelected} />
      <TabPanel idPrefix={ID_PREFIX} id="station" selected={selected === 'station'}>
        {location === undefined ? <StationPage api={services} /> : <StationPage api={services} location={location} />}
      </TabPanel>
      {LATER_PAGES.map(({ id, icon }) => (
        <TabPanel key={id} idPrefix={ID_PREFIX} id={id} selected={selected === id}>
          <Card>
            <CardBody>
              <EmptyState icon={icon} title={t(`antennaAlignment.tabs.${id}`)} badge={<StateBadge state="Not Implemented" />}>
                {t('antennaAlignment.notImplemented')}
              </EmptyState>
            </CardBody>
          </Card>
        </TabPanel>
      ))}
    </>
  );
}
