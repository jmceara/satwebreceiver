// SPDX-License-Identifier: GPL-3.0-or-later

import { Compass, Crosshair, MapPin, Orbit, Radio, Satellite, Smartphone, Wand } from 'lucide-react';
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
import { PhoneAlignment, type PhoneApi, type PhoneDevice } from './PhoneAlignment';
import { PointingPage, type PointingApi } from './PointingPage';
import { SatellitePage, type SatelliteApi } from './SatellitePage';
import { SignalPage, type SignalServices } from './SignalPage';
import { StationPage, type LocationService, type StationApi } from './StationPage';
import type { TonePlayerFactory } from './alignmentTone';

const ID_PREFIX = 'antenna-alignment';

/** The pages of later tasks: each says it is not delivered and simulates nothing. */
const LATER_PAGES = [{ id: 'assistant', icon: Wand }] as const;

const TAB_ICONS = {
  antenna: Radio,
  satellite: Satellite,
  orbit: Orbit,
  pointing: Crosshair,
  phone: Smartphone,
  signal: Compass,
} as const;

/** The tabs after the Station, in menu order; the Orbit page is delivered (task 110), the Pointing page (task 113), the Phone page (task 259) and the Signal page (task 114), the assistant is not. */
const ORDER = ['antenna', 'satellite', 'orbit', 'pointing', 'phone', 'signal', 'assistant'] as const;

/** The Antenna Alignment module: the Station page (task 107) and the pages that follow. */
export function AntennaAlignmentPage({
  services = api,
  satelliteServices = api,
  orbitServices = api,
  pointingServices = api,
  phoneServices = api,
  phoneDevice,
  location,
  signal,
  tone,
}: {
  readonly services?: StationApi;
  /** The services of the Satellite page: the configuration and the satellite profiles. */
  readonly satelliteServices?: SatelliteApi;
  /** The services of the Orbit page: the configuration and the orbital data. */
  readonly orbitServices?: OrbitApi;
  /** The services of the Pointing page: the configuration, the tracked satellites and their profiles, and the angles. */
  readonly pointingServices?: PointingApi;
  /** The services of the Phone page: the pointing services, the station save and the orbital refresh. */
  readonly phoneServices?: PhoneApi;
  /** The sensors, the location and the wake lock of the browser; tests give their own. */
  readonly phoneDevice?: PhoneDevice;
  readonly location?: LocationService | null;
  readonly signal?: SignalServices;
  readonly tone?: TonePlayerFactory;
}) {
  const { t } = useI18n();
  const [selected, setSelected] = useState('station');
  const items: TabItem[] = [
    { id: 'station', label: t('antennaAlignment.tabs.station'), icon: MapPin },
    ...ORDER.map((id) => ({
      id,
      label: t(`antennaAlignment.tabs.${id}`),
      icon: id === 'assistant' ? Wand : TAB_ICONS[id],
    })),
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
      <TabPanel idPrefix={ID_PREFIX} id="pointing" selected={selected === 'pointing'}>
        {/* Mounted only while its tab is shown: the angles are read, and polled when asked, only while the page is open. */}
        {selected === 'pointing' && <PointingPage api={pointingServices} onOpenTab={setSelected} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="phone" selected={selected === 'phone'}>
        {/* Mounted only while its tab is shown: the sensors and the screen lock run only while the page is open. */}
        {selected === 'phone' && (
          <PhoneAlignment api={phoneServices} onOpenTab={setSelected} {...(phoneDevice === undefined ? {} : { device: phoneDevice })} />
        )}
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
