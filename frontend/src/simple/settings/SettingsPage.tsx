// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState, type ReactNode } from 'react';

import type { SdrDevice } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { useOptionalSession } from '../../app/session';
import { currentTheme, setTheme, type Theme } from '../../app/theme';
import { useThemeSwitch } from '../../layout/useThemeSwitch';
import type { Language } from '../../i18n/language';
import { useI18n } from '../../i18n/useI18n';
import { isActive } from '../../modules/pipeline-manager/parameters';
import type { SatelliteChoice } from '../../modules/configuration/simpleSetup';
import { DEFAULT_PIPELINE_ID } from '../../modules/satellite-manager/SatelliteManagerPage';
import { useOptionalPreferencesService } from '../../shared/preferences';
import { Link, useLocation, useNavigate } from 'react-router';
import { SimpleIcon, type SimpleIconName } from '../icons';
import { useSimpleLayer } from '../layerContext';
import { SimpleNote, SimplePill, SimpleSwitch } from '../pieces';
import { SIMPLE_ALIGN } from '../place';
import { liveReceptions } from '../reception';
import { useStation } from '../useStation';
import { shownTypes } from '../pictureTypes';
import { KeepSheet } from './KeepSheet';
import { TypesSheet } from './TypesSheet';
import { MarkSheet } from './MarkSheet';
import { readMark } from '../watermark';
import { diskSpace, keptDays } from './pictureTime';
import { PlaceSheet } from './PlaceSheet';
import { ReceiverSheet } from './ReceiverSheet';
import { SatelliteSheet } from './SatelliteSheet';
import { AdvancedSheet } from './AdvancedSheet';
import { BiasSheet } from './BiasSheet';
import { shortName } from './satelliteOffer';
import {
  applyReceiver,
  biasTeeOf,
  deviceEntries,
  placeOf,
  rememberedSatellite,
  saveBiasTee,
  saveSatellite,
  type ReceiverRefusal, sectionOf } from './stationDocument';
import { useKeptTime, usePlaceText, useReceiverName } from './texts';
import { useOffer } from './useOffer';
import { useReceiverCapabilities } from './useReceiverCapabilities';
import { FailureNote, useSaving } from './useSaving';

type SheetName = 'place' | 'satellite' | 'receiver' | 'bias' | 'keep' | 'types' | 'mark' | 'advanced';

/** Settings of the Simple mode: the station, the space, the appearance and the way to the Advanced mode. */
export function SettingsPage() {
  const { t } = useI18n();
  const seesStation = useCan('config.view');
  return (
    <div className="sm-settings">
      <h1 tabIndex={-1}>{t('simpleApp.settings')}</h1>
      <OpenStationNote />
      {seesStation ? (
        <StationSections />
      ) : (
        <SimpleNote tone="info" icon="info" title={t('simpleApp.viewer.title')}>
          {t('simpleApp.viewer.text')}
        </SimpleNote>
      )}
      <Appearance />
      <MoreSection />
      <Account />
    </div>
  );
}

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  return (
    <section>
      <h2>{title}</h2>
      <div className="sm-rows">{children}</div>
    </section>
  );
}

/** One fact and the button that changes it; without the permission it is only the fact. */
function Row({ icon, title, value, onChange }: { readonly icon: SimpleIconName; readonly title: string; readonly value: string; readonly onChange: (() => void) | null }) {
  const { t } = useI18n();
  const inside = (
    <>
      <SimpleIcon name={icon} />
      <span className="sm-row-text">
        <b>{title}</b>
        <span>{value}</span>
      </span>
      {onChange !== null && <span className="sm-row-go">{t('simpleApp.change')}</span>}
    </>
  );
  return onChange === null ? (
    <div className="sm-row">{inside}</div>
  ) : (
    <button type="button" className="sm-row" onClick={onChange}>
      {inside}
    </button>
  );
}

/** Another screen sent the person here to answer where the station is. */
/** The question that another screen sent the person to answer. */
const askedFor = (state: unknown) => (typeof state === 'object' && state !== null && 'ask' in state && (state.ask === 'place' || state.ask === 'keep') ? state.ask : null);

function StationSections() {
  const { t } = useI18n();
  const { say } = useSimpleLayer();
  const navigate = useNavigate();
  const { services, devices, pipelines, reception, device } = useStation();
  const { api, retention } = services;
  const { state } = useLocation() as { readonly state: unknown };
  const canChange = useCan('config.change');
  const canKeep = useCan('storage.manage');
  const placeText = usePlaceText();
  const nameOf = useReceiverName();
  const keptTime = useKeptTime();
  const [sheet, setSheet] = useState<SheetName | null>(() => (canChange || askedFor(state) === 'keep' ? askedFor(state) : null));

  const config = useRequest(useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]));
  const document = config.data;
  const place = document === null ? null : placeOf(document);
  const offer = useOffer(api, place);
  const kept = useRequest(useCallback((signal: AbortSignal) => retention.getRetention({ signal }), [retention]));
  const monitor = useRequest(useCallback((signal: AbortSignal) => api.getMonitorSnapshot({ signal }), [api]));

  // Before there is a reception, the receiver is the one that has settings already, when it is the only one.
  const known = devices.status === 'ready' ? devices.list.devices.filter((candidate) => candidate.detected && candidate.driver !== 'file') : [];
  const entries = document === null ? {} : deviceEntries(document);
  const configured = known.filter((candidate) => Object.hasOwn(entries, candidate.id));
  const receiver: SdrDevice | null = device ?? (reception === null && configured.length === 1 ? (configured[0] ?? null) : null);
  const receiverId = reception?.source ?? receiver?.id ?? null;
  const capabilities = useReceiverCapabilities(receiverId, receiver, canChange);

  const biasTurn = useSaving(() => {
    config.reload();
  });

  if (document === null || pipelines.status === 'loading' || devices.status === 'loading') {
    return config.status === 'error' ? (
      <SimpleNote
        tone="bad"
        icon="warning"
        title={t('simpleApp.failure.title')}
        action={
          <button type="button" className="sm-btn" onClick={config.reload}>
            {t('simpleApp.tryAgain')}
          </button>
        }
      >
        {t('simpleApp.failure.noAnswer')}
      </SimpleNote>
    ) : (
      <p role="status" aria-busy="true">
        {t('simpleApp.loading')}
      </p>
    );
  }

  const close = () => {
    setSheet(null);
  };
  const refresh = () => {
    config.reload();
    if (pipelines.status !== 'error') pipelines.reload();
    if (devices.status !== 'error') devices.reload();
  };
  const saved = () => {
    close();
    refresh();
    say(t('simpleApp.saved'));
  };

  const several = pipelines.status === 'ready' && liveReceptions(pipelines.list.instances).length > 1;
  const changes = canChange && !several;
  const satelliteId = reception?.satellite ?? rememberedSatellite(document);
  const satellite = offer.data?.list.profiles.find((view) => view.profile.id === satelliteId) ?? null;
  const choice = offer.data?.choices.find((candidate) => candidate.view.profile.id === satelliteId) ?? null;
  const best = offer.data?.offer.best?.choice.view.profile.id;
  const satelliteText =
    satelliteId === null
      ? t('simpleApp.satellite.notChosen')
      : t(best === satelliteId ? 'simpleApp.satellite.valueBest' : 'simpleApp.satellite.value', { name: satellite === null ? satelliteId : shortName(satellite) });

  let receiverText: string;
  if (receiver === null) receiverText = t(reception !== null ? 'simpleApp.receiver.unplugged' : known.length === 0 ? 'simpleApp.receiver.noneTitle' : 'simpleApp.receiver.notChosen');
  else {
    const running = reception !== null && isActive(reception.state.name);
    receiverText = t(!receiver.detected ? 'simpleApp.receiver.valueUnplugged' : running ? 'simpleApp.receiver.valueWorking' : 'simpleApp.receiver.valueStopped', { name: nameOf(receiver) });
  }

  /** The saved reception applies when it starts again; a stopped one stays stopped. */
  const startAgain = async () => {
    if (reception !== null && isActive(reception.state.name)) await api.commandPipeline(reception.name, 'restart');
  };

  const changeReceiver = async (next: SdrDevice, satelliteChoice: SatelliteChoice): Promise<ReceiverRefusal | null> => {
    const refusal = await applyReceiver(api, document, {
      device: next,
      choice: satelliteChoice,
      reception: reception?.name ?? null,
      biasTee: biasTeeOf(document, next.id),
    });
    if (refusal === null) await startAgain();
    return refusal;
  };

  const changeSatellite = async (next: SatelliteChoice) => {
    if (reception !== null) {
      await saveSatellite(api, document, reception.name, next);
      await startAgain();
      return;
    }
    // Without a reception: it is created when the receiver leaves no doubt, otherwise the satellite is remembered.
    const only = known.length === 1 ? known[0] : undefined;
    if (only?.availability.state === 'free' && (await changeReceiver(only, next)) === null) return;
    await api.selectSatellite(DEFAULT_PIPELINE_ID, next.view.profile.id, document.revision);
  };

  const biasOn = receiverId !== null && biasTeeOf(document, receiverId);
  const hasBias = capabilities.data?.capabilities?.biasTee.supported ?? null;
  const setBias = (on: boolean) =>
    biasTurn.run(async () => {
      if (receiverId === null) return;
      const open = receiver?.availability.lifecycle === 'connected' || receiver?.availability.lifecycle === 'streaming';
      // An open receiver changes at once, and the station keeps the choice; a closed one gets it when it connects.
      if (open) await api.changeSdrSettings(receiverId, { biasTee: on });
      else await saveBiasTee(api, document, receiverId, on);
    });

  const space = monitor.data === null ? null : diskSpace(monitor.data);
  const days = kept.data === null ? null : keptDays(kept.data.policies);

  return (
    <>
      <Section title={t('simpleApp.station')}>
        <Row icon="pin" title={t('simpleApp.place.title')} value={place === null ? t('simpleApp.place.none') : placeText(place)} onChange={canChange ? () => { setSheet('place'); } : null} />
        <Row icon="satellite" title={t('simpleApp.satellite.title')} value={satelliteText} onChange={changes && offer.data !== null ? () => { setSheet('satellite'); } : null} />
        <Row icon="usb" title={t('simpleApp.receiver.title')} value={receiverText} onChange={changes ? () => { setSheet('receiver'); } : null} />
        <div className="sm-row">
          <SimpleIcon name="bolt" />
          <SimpleSwitch
            label={t('simpleApp.bias.title')}
            help={t(receiverId === null ? 'simpleApp.bias.noReceiver' : hasBias === false ? 'simpleApp.bias.unsupported' : 'simpleApp.bias.help')}
            state={t(biasOn ? 'simpleApp.bias.on' : 'simpleApp.bias.off')}
            on={biasOn}
            disabled={!canChange || receiverId === null || biasTurn.busy || (!biasOn && hasBias !== true)}
            onPress={() => {
              if (biasOn) void setBias(false);
              else setSheet('bias');
            }}
          />
        </div>
      </Section>
      {several && (
        <SimpleNote tone="info" icon="info" title={t('simpleApp.several.title')}>
          {t('simpleApp.several.text')}
        </SimpleNote>
      )}
      {sheet !== 'bias' && <FailureNote failure={biasTurn.failure} />}

      <Section title={t('simpleApp.picturesSection')}>
        <Row
          icon="images"
          title={t('simpleApp.types.title')}
          value={shownTypes(document).map((type) => t(`simpleApp.types.name.${type.id}`)).join(', ')}
          onChange={canChange ? () => { setSheet('types'); } : null}
        />
        <Row
          icon="mark"
          title={t('simpleApp.mark.title')}
          value={t(!readMark(sectionOf(document, 'images')['watermark']).on ? 'simpleApp.mark.off' : readMark(sectionOf(document, 'images')['watermark']).advanced ? 'simpleApp.mark.onAdvanced' : 'simpleApp.mark.on')}
          onChange={canChange ? () => { setSheet('mark'); } : null}
        />
      </Section>

      <Section title={t('simpleApp.space.title')}>
        <div className="sm-row">
          <SimpleIcon name="disk" />
          <div className="sm-row-text">
            <b>{t(space === null ? 'simpleApp.space.unknown' : space.almostFull ? 'simpleApp.space.almostFull' : 'simpleApp.space.plenty')}</b>
            {space !== null && (
              <div className="sm-disk">
                <i style={{ width: `${String(Math.min(100, Math.max(0, space.usedPercent)))}%` }} />
              </div>
            )}
            <span>
              {space?.almostFull === true && space.availableBytes !== null
                ? t('simpleApp.space.left', { size: Math.round(space.availableBytes / 1e9) })
                : t(days === null ? 'simpleApp.space.notDeleted' : 'simpleApp.space.deleted')}
            </span>
          </div>
        </div>
        <Row
          icon="images"
          title={t('simpleApp.keep.title')}
          value={kept.data === null ? t(kept.status === 'error' ? 'simpleApp.failure.noAnswer' : 'simpleApp.loading') : days === null ? t('simpleApp.keep.always') : keptTime(days)}
          onChange={canKeep && kept.data !== null ? () => { setSheet('keep'); } : null}
        />
      </Section>

      {sheet === 'types' && <TypesSheet document={document} policies={kept.data?.policies ?? []} canChange={canChange && canKeep} onClose={close} onSaved={saved} />}
      {sheet === 'mark' && <MarkSheet document={document} canChange={canChange} onClose={close} onSaved={saved} />}
      {sheet === 'place' && <PlaceSheet document={document} onClose={close} onSaved={saved} />}
      {sheet === 'satellite' && offer.data !== null && (
        <SatelliteSheet
          offer={offer.data.offer}
          current={satelliteId}
          hasPlace={place !== null}
          onSetPlace={() => {
            setSheet('place');
          }}
          onSave={changeSatellite}
          onClose={close}
          onSaved={() => {
            saved();
            // Each satellite is in another place of the sky.
            if (satelliteId !== null) void navigate(SIMPLE_ALIGN);
          }}
        />
      )}
      {sheet === 'receiver' && (
        <ReceiverSheet
          needsSatellite={choice === null}
          onChooseSatellite={() => {
            setSheet('satellite');
          }}
          onUse={(next) => (choice === null ? Promise.resolve('cannotReceive' as const) : changeReceiver(next, choice))}
          onClose={close}
          onSaved={saved}
        />
      )}
      {sheet === 'bias' && <BiasSheet onClose={close} onTurnOn={() => void setBias(true)} />}
      {sheet === 'keep' && canKeep && kept.data !== null && (
        <KeepSheet
          policies={kept.data.policies}
          rules={shownTypes(document).flatMap((type) => type.rules)}
          onClose={close}
          onSaved={() => {
            kept.reload();
            saved();
          }}
        />
      )}
    </>
  );
}

function Appearance() {
  const { t, language, setLanguage } = useI18n();
  const preferences = useOptionalPreferencesService();
  // Follows a change made on another screen or device.
  useThemeSwitch();
  const [chosen, setChosen] = useState<Theme>(currentTheme);
  const theme = currentTheme();
  return (
    <Section title={t('simpleApp.appearance')}>
      <div className="sm-row sm-wrap">
        <SimpleIcon name="language" />
        <span className="sm-row-text">
          <b>{t('layout.language')}</b>
        </span>
        <SimplePill<Language>
          label={t('layout.language')}
          value={language}
          options={[
            { value: 'pt-BR', text: t('simpleApp.portuguese') },
            { value: 'en', text: t('simpleApp.english') },
          ]}
          onChoose={setLanguage}
        />
      </div>
      <div className="sm-row sm-wrap">
        <SimpleIcon name="moon" />
        <span className="sm-row-text">
          <b>{t('simpleApp.theme')}</b>
        </span>
        <SimplePill<Theme>
          label={t('simpleApp.theme')}
          value={chosen === theme ? chosen : theme}
          options={[
            { value: 'light', text: t('layout.themeLight') },
            { value: 'dark', text: t('layout.themeDark') },
          ]}
          onChoose={(next) => {
            if (preferences === null) setTheme(next);
            else preferences.update({ theme: next });
            setChosen(next);
          }}
        />
      </div>
    </Section>
  );
}

/** While no administrator exists, anyone who reaches the station can change it: the notice of the full interface (task 173). */
function OpenStationNote() {
  const { t } = useI18n();
  if (useOptionalSession()?.setup?.open !== true) return null;
  return (
    <SimpleNote
      tone="warn"
      icon="warning"
      title={t('simpleApp.account.openTitle')}
      action={
        <Link className="sm-btn" to="/administration">
          {t('simpleApp.account.create')}
        </Link>
      }
    >
      {t('simpleApp.account.openText')}
    </SimpleNote>
  );
}

/** Who is signed in and the way out; nothing while the station asks nobody to sign in. */
function Account() {
  const { t } = useI18n();
  const session = useOptionalSession();
  // On success the sign-in screen takes the place of this one.
  const leaving = useSaving(() => undefined);
  if (session?.user == null) return null;
  const { user, signOut } = session;
  return (
    <>
      <Section title={t('simpleApp.account.section')}>
        <button type="button" className="sm-row" disabled={leaving.busy} onClick={() => void leaving.run(signOut)}>
          <SimpleIcon name="leave" />
          <span className="sm-row-text">
            <b>{t('simpleApp.account.signOut')}</b>
            <span>{t('simpleApp.account.signedIn', { name: user.name })}</span>
          </span>
        </button>
      </Section>
      {leaving.failure !== null && (
        <SimpleNote tone="bad" icon="warning" title={t('simpleApp.account.signOutFailed')} alert>
          {t('simpleApp.failure.noAnswer')}
        </SimpleNote>
      )}
    </>
  );
}

function MoreSection() {
  const { t } = useI18n();
  const [asking, setAsking] = useState(false);
  const close = () => {
    setAsking(false);
  };
  return (
    <>
      <Section title={t('simpleApp.advanced.section')}>
        <div className="sm-row">
          <SimpleIcon name="advanced" />
          <SimpleSwitch
            label={t('simpleApp.advanced.title')}
            help={t('simpleApp.advanced.help')}
            state={t('simpleApp.advanced.off')}
            on={false}
            onPress={() => {
              setAsking(true);
            }}
          />
        </div>
      </Section>
      {asking && <AdvancedSheet onClose={close} />}
    </>
  );
}
