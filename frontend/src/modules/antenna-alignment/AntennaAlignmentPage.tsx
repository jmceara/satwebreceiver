// SPDX-License-Identifier: GPL-3.0-or-later

import { Compass, Crosshair, MapPin, Orbit, Radio, Satellite, Wand } from 'lucide-react';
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
import { AntennaPage } from './AntennaPage';
import { OrbitPage, type OrbitApi } from './OrbitPage';
import { SatellitePage, type SatelliteApi } from './SatellitePage';
import { SignalPage, type SignalServices } from './SignalPage';
import { StationPage, type LocationService, type StationApi } from './StationPage';
import type { TonePlayerFactory } from './alignmentTone';

const ID_PREFIX = 'antenna-alignment';

/** The pages of later tasks: each says it is not delivered and simulates nothing. */
const LATER_PAGES = [
  { id: 'pointing', icon: Crosshair },
  { id: 'assistant', icon: Wand },
] as const;

/** The tabs after the Station, in menu order; the Orbit page is delivered (task 110) and the Signal page (task 114), the others are not. */
const ORDER = ['antenna', 'satellite', 'orbit', 'pointing', 'signal', 'assistant'] as const;

/** The Antenna Alignment module: the Station page (task 107) and the pages that follow. */
export function AntennaAlignmentPage({
  services = api,
  satelliteServices = api,
  orbitServices = api,
  location,
  signal,
  tone,
}: {
  readonly services?: StationApi;
  /** The services of the Satellite page: the configuration and the satellite profiles. */
  readonly satelliteServices?: SatelliteApi;
  /** The services of the Orbit page: the configuration and the orbital data. */
  readonly orbitServices?: OrbitApi;
  readonly location?: LocationService | null;
  readonly signal?: SignalServices;
  readonly tone?: TonePlayerFactory;
}) {
  const { t } = useI18n();
  const [selected, setSelected] = useState('station');
  const items: TabItem[] = [
    { id: 'station', label: t('antennaAlignment.tabs.station'), icon: MapPin },
    ...ORDER.map((id) => {
      const icon =
        id === 'antenna'
          ? Radio
          : id === 'satellite'
            ? Satellite
            : id === 'orbit'
              ? Orbit
              : id === 'signal'
                ? Compass
                : (LATER_PAGES.find((page) => page.id === id)?.icon ?? Compass);
      return { id, label: t(`antennaAlignment.tabs.${id}`), icon };
    }),
  ];
  return (
    <>
      <PageHeader title={t('modules.antennaAlignment')} />
      <Tabs label={t('antennaAlignment.tabsLabel')} idPrefix={ID_PREFIX} items={items} selected={selected} onSelect={setSelected} />
      <TabPanel idPrefix={ID_PREFIX} id="station" selected={selected === 'station'}>
        {location === undefined ? <StationPage api={services} /> : <StationPage api={services} location={location} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="antenna" selected={selected === 'antenna'}>
        <AntennaPage api={services} />
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="satellite" selected={selected === 'satellite'}>
        {/* Mounted only while its tab is shown, so the profiles are read when the page is opened. */}
        {selected === 'satellite' && <SatellitePage api={satelliteServices} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="orbit" selected={selected === 'orbit'}>
        {/* Mounted only while its tab is shown, so the orbital data are read when the page is opened. */}
        {selected === 'orbit' && <OrbitPage api={orbitServices} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="signal" selected={selected === 'signal'}>
        {/* Mounted only while its tab is shown: the signal is read only while the page is open. */}
        {selected === 'signal' && <SignalPage {...(signal === undefined ? {} : { services: signal })} {...(tone === undefined ? {} : { tone })} />}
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
