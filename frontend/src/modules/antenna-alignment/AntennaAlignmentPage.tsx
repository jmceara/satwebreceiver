// SPDX-License-Identifier: GPL-3.0-or-later

import { CalendarClock, Compass, Crosshair, MapPin, Orbit, Radio, Satellite, Smartphone, Wand } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useNavigate, useParams } from 'react-router';

import { api } from '../../api';
import { TabPanel } from '../../components/TabPanel';
import { Tabs, type TabItem } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { useInterfaceMode } from '../../shared/interfaceMode';
import { AlignmentAssistant, type AssistantApi } from './AlignmentAssistant';
import { AntennaPage } from './AntennaPage';
import { OrbitPage, type OrbitApi } from './OrbitPage';
import { PassesPage, type PassesApi } from './PassesPage';
import { PhoneAlignment, type PhoneApi, type PhoneDevice } from './PhoneAlignment';
import { PointField } from './PointField';
import { PointingPage, type PointingApi } from './PointingPage';
import { SatellitePage, type SatelliteApi } from './SatellitePage';
import { SignalPage, type SignalServices } from './SignalPage';
import { StationPage, type LocationService, type StationApi } from './StationPage';
import type { TonePlayerFactory } from './alignmentTone';

const ID_PREFIX = 'antenna-alignment';

const TAB_ICONS = {
  antenna: Radio,
  satellite: Satellite,
  orbit: Orbit,
  pointing: Crosshair,
  passes: CalendarClock,
  phone: Smartphone,
  signal: Compass,
  assistant: Wand,
} as const;

/** The tabs after the Station, in menu order; the Orbit page is delivered (task 110), the Pointing page (task 113), the Passes page (task 208), the Phone page (task 259), the Signal page (task 114) and the Assistant (task 115). */
const ORDER = ['antenna', 'satellite', 'orbit', 'pointing', 'passes', 'phone', 'signal', 'assistant'] as const;

/**
 * What the Simple mode offers (task 448): where the station is, the phone that points the antenna and the signal. The
 * satellite is chosen with the reception. Any other tab opens from its address, or from a button of these
 * three that needs it, and is then listed too, so the page never shows a tab that is not in the list.
 */
const SIMPLE_TABS: readonly string[] = ['station', 'phone', 'signal'];

/** The base address of the module; the Station tab is at it, each other tab at `/antenna-alignment/<tab>` (task 341). */
const BASE = '/antenna-alignment';

/** The tab an address names: the Station for none, `null` for a name that is not a tab. */
function tabOf(name: string | undefined): string | null {
  if (name === undefined || name === 'station') return 'station';
  return (ORDER as readonly string[]).includes(name) ? name : null;
}

/** The address of a tab. */
export function tabPath(tab: string): string {
  return tab === 'station' ? BASE : `${BASE}/${tab}`;
}

/** The Antenna Alignment module: the Station page (task 107) and the pages that follow. */
export function AntennaAlignmentPage({
  services = api,
  satelliteServices = api,
  orbitServices = api,
  pointingServices = api,
  passesServices = api,
  phoneServices = api,
  phoneDevice,
  assistantServices = api,
  assistantCompact,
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
  /** The services of the Passes page: the pass prediction. */
  readonly passesServices?: PassesApi;
  /** The services of the Phone page: the pointing services, the station save and the orbital refresh. */
  readonly phoneServices?: PhoneApi;
  /** The sensors, the location and the wake lock of the browser; tests give their own. */
  readonly phoneDevice?: PhoneDevice;
  /** The services of the Assistant: the pointing, signal, receiver and log services and its own state. */
  readonly assistantServices?: AssistantApi;
  /** Forces the phone layout of the Assistant (or the wide one); the screen decides when absent. */
  readonly assistantCompact?: boolean;
  readonly location?: LocationService | null;
  readonly signal?: SignalServices;
  readonly tone?: TonePlayerFactory;
}) {
  const { t } = useI18n();
  const navigate = useNavigate();
  // The tab is in the address (ADR-038 Amendment 2): `/antenna-alignment/<tab>`, the Station at the base; the
  // Satellite tab is a collection and takes its item and section after it.
  const named = useParams<{ tab?: string }>().tab;
  const selected = tabOf(named) ?? 'station';
  const { mode } = useInterfaceMode();
  /** Whether the Signal tab opens in the field mode (asked by the assistant on a phone). */
  const [signalField, setSignalField] = useState(false);
  /** Whether the full-screen Point view covers the module (task 334); the tab selected below returns when it is left. */
  const [pointField, setPointField] = useState(false);
  const setSelected = (id: string) => {
    if (id !== selected) void navigate(tabPath(id));
  };
  const select = (id: string) => {
    setSignalField(false);
    setSelected(id);
  };
  // An address that names no tab opens the Station at its own address.
  useEffect(() => {
    if (tabOf(named) === null) void navigate(BASE, { replace: true });
  }, [named, navigate]);
  // The field mode of the Signal tab is asked for one visit: leaving the tab (also with the back button) drops it.
  const [shownTab, setShownTab] = useState(selected);
  if (shownTab !== selected) {
    setShownTab(selected);
    if (shownTab === 'signal') setSignalField(false);
  }
  const items: TabItem[] = [
    { id: 'station', label: t('antennaAlignment.tabs.station'), icon: MapPin },
    ...ORDER.map((id) => ({
      id,
      label: t(`antennaAlignment.tabs.${id}`),
      icon: TAB_ICONS[id],
    })),
  ].filter((item) => mode === 'advanced' || item.id === selected || SIMPLE_TABS.includes(item.id));
  if (pointField) {
    return (
      <PointField
        api={phoneServices}
        device={phoneDevice}
        mode="point"
        onMode={() => {
          // The Signal mode of the full-screen view is the field mode of the Signal tab.
          setPointField(false);
          setSignalField(true);
          setSelected('signal');
        }}
        onExit={() => {
          setPointField(false);
        }}
      />
    );
  }
  return (
    <>
      <PageHeader title={t('modules.antennaAlignment')} />
      <Tabs label={t('antennaAlignment.tabsLabel')} idPrefix={ID_PREFIX} items={items} selected={selected} onSelect={select} />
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
      <TabPanel idPrefix={ID_PREFIX} id="passes" selected={selected === 'passes'}>
        {/* Mounted only while its tab is shown: the passes are predicted, and the countdown runs, only while the page is open. */}
        {selected === 'passes' && <PassesPage api={passesServices} onOpenTab={setSelected} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="phone" selected={selected === 'phone'}>
        {/* Mounted only while its tab is shown: the sensors and the screen lock run only while the page is open. */}
        {selected === 'phone' && (
          <PhoneAlignment
            api={phoneServices}
            onOpenTab={setSelected}
            onOpenField={() => {
              setPointField(true);
            }}
            {...(phoneDevice === undefined ? {} : { device: phoneDevice })}
          />
        )}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="signal" selected={selected === 'signal'}>
        {/* Mounted only while its tab is shown: the signal is read only while the page is open. */}
        {selected === 'signal' && (
          <SignalPage
            {...(signal === undefined ? {} : { services: signal })}
            {...(tone === undefined ? {} : { tone })}
            initialField={signalField}
            onOpenPoint={() => {
              // The Point mode of the full-screen view replaces the Signal one; leaving it returns to the full Signal page.
              setSignalField(false);
              setPointField(true);
            }}
          />
        )}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="assistant" selected={selected === 'assistant'}>
        {/* Mounted only while its tab is shown: its place is read from the station when it is opened. */}
        {selected === 'assistant' && (
          <AlignmentAssistant
            api={assistantServices}
            {...(signal === undefined ? {} : { signal })}
            {...(tone === undefined ? {} : { tone })}
            {...(signal === undefined ? {} : { live: signal })}
            {...(assistantCompact === undefined ? {} : { compact: assistantCompact })}
            onOpenTab={setSelected}
            onOpenField={() => {
              setSignalField(true);
              setSelected('signal');
            }}
          />
        )}
      </TabPanel>
    </>
  );
}
