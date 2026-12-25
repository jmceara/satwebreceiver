// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Navigate, useNavigate } from 'react-router';

import type { ConfigDocument } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useI18n } from '../../i18n/useI18n';
import { DEFAULT_PIPELINE_ID } from '../../modules/satellite-manager/SatelliteManagerPage';
import { SimpleIcon, SimpleLogo } from '../icons';
import { SimpleNote, SimpleSwitch } from '../pieces';
import { SIMPLE_ANTENNA, SIMPLE_HOME } from '../place';
import { AdvancedSheet } from '../settings/AdvancedSheet';
import { BiasSheet } from '../settings/BiasSheet';
import { ReceiverFields, RefusedReceiver, useReceivers } from '../settings/ReceiverSheet';
import { SatelliteFields } from '../settings/SatelliteSheet';
import { applyReceiver, placeOf, rememberedSatellite, savePlace, type Place, type ReceiverRefusal } from '../settings/stationDocument';
import { useOffer } from '../settings/useOffer';
import { useReceiverCapabilities } from '../settings/useReceiverCapabilities';
import { FailureNote, useSaving } from '../settings/useSaving';
import { useStation } from '../useStation';
import { FIRST_RUN_STEPS, FIRST_RUN_TOTAL, firstMissingStep, type FirstRunStep } from './firstRunStep';
import { PlaceFields, type ChosenPlace } from './PlaceFields';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/**
 * The first run (task 440): where the station is, which satellite and which receiver, one question per screen. Each answer is
 * saved by the station when the person continues.
 */
export function FirstRunPage() {
  const { t } = useI18n();
  const { services, pipelines, reception } = useStation();
  const { api } = services;
  const config = useRequest(useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]));
  // A station that receives already has nothing to ask. Decided once: the last step creates the reception.
  const [asks, setAsks] = useState<boolean | null>(null);
  if (asks === null && pipelines.status === 'ready') setAsks(reception === null);

  if (asks === false) return <Navigate to={SIMPLE_HOME} replace />;
  if (asks === true && config.data !== null) return <Questions initial={config.data} />;
  return (
    <main id="main-content" className="sm-scroll" tabIndex={-1}>
      <div className="sm-question">
        <h1 tabIndex={-1}>{t('simpleApp.setup.title')}</h1>
        {config.status === 'error' || pipelines.status === 'error' ? (
          <SimpleNote
            tone="bad"
            icon="warning"
            title={t('simpleApp.failure.title')}
            action={
              <button
                type="button"
                className="sm-btn"
                onClick={() => {
                  config.reload();
                  if (pipelines.status === 'error') window.location.reload();
                }}
              >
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
        )}
      </div>
    </main>
  );
}

function Questions({ initial }: { readonly initial: ConfigDocument }) {
  const { services } = useStation();
  const { api } = services;
  const [step, setStep] = useState<FirstRunStep>(() => firstMissingStep(initial));
  const [place, setPlace] = useState<Place | null>(() => placeOf(initial));
  const [satellite, setSatellite] = useState(() => rememberedSatellite(initial));
  /** The answers go on the configuration as it is now: each step before this one changed it. */
  const current = () => api.getConfig();

  if (step === 'place')
    return (
      <PlaceStep
        stored={place}
        onSkip={() => {
          setStep('satellite');
        }}
        onSave={async (chosen) => {
          if (chosen !== null) {
            await savePlace(api, await current(), chosen);
            setPlace(chosen);
          }
          setStep('satellite');
        }}
      />
    );
  if (step === 'satellite')
    return (
      <SatelliteStep
        place={place}
        stored={satellite}
        onSetPlace={() => {
          setStep('place');
        }}
        onSave={async (id) => {
          if (id !== satellite) await api.selectSatellite(DEFAULT_PIPELINE_ID, id, (await current()).revision);
          setSatellite(id);
          setStep('receiver');
        }}
      />
    );
  return (
    <ReceiverStep
      place={place}
      satellite={satellite}
      onBack={() => {
        setStep('satellite');
      }}
      current={current}
    />
  );
}

/** The frame of one question: the way back or the name, the step, the question and the answer at the bottom. */
function StepFrame({
  step,
  title,
  lead,
  onBack,
  footer,
  children,
}: {
  readonly step: FirstRunStep;
  readonly title: string;
  readonly lead: string | null;
  readonly onBack: (() => void) | null;
  readonly footer: ReactNode;
  readonly children: ReactNode;
}) {
  const { t } = useI18n();
  const heading = useRef<HTMLHeadingElement>(null);
  const number = FIRST_RUN_STEPS.indexOf(step) + 1;
  // Each question starts at its title, for the keyboard and for a screen reader.
  useEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [step]);
  return (
    <>
      <header className="sm-hd">
        <div className="sm-brand">
          {onBack === null ? (
            <SimpleLogo />
          ) : (
            <button type="button" className="sm-icon-btn" aria-label={t('simpleApp.setup.back')} onClick={onBack}>
              <SimpleIcon name="back" />
            </button>
          )}
          <span>{onBack === null ? PRODUCT_NAME : t('simpleApp.setup.back')}</span>
        </div>
        <span className="sm-step">{t('simpleApp.setup.step', { step: number, total: FIRST_RUN_TOTAL })}</span>
      </header>
      <div className="sm-progress" aria-hidden="true">
        {Array.from({ length: FIRST_RUN_TOTAL }, (_, index) => (
          <i key={index} className={index < number ? 'sm-on' : undefined} />
        ))}
      </div>
      <main id="main-content" className="sm-scroll" tabIndex={-1}>
        <div className="sm-question">
          <div>
            <h1 ref={heading} tabIndex={-1}>
              {title}
            </h1>
            {lead !== null && <p className="sm-lead">{lead}</p>}
          </div>
          {children}
        </div>
      </main>
      <div className="sm-foot">
        <div>{footer}</div>
      </div>
    </>
  );
}

function ContinueButton({ disabled, busy, onPress }: { readonly disabled: boolean; readonly busy: boolean; readonly onPress: () => void }) {
  const { t } = useI18n();
  return (
    <button type="button" className="sm-btn sm-primary" disabled={disabled || busy} onClick={onPress}>
      {t(busy ? 'simpleApp.saving' : 'simpleApp.setup.continue')}
    </button>
  );
}

function PlaceStep({
  stored,
  onSkip,
  onSave,
}: {
  readonly stored: Place | null;
  readonly onSkip: () => void;
  /** `null` keeps the stored place. */
  readonly onSave: (place: ChosenPlace | null) => Promise<void>;
}) {
  const { t } = useI18n();
  const [chosen, setChosen] = useState<ChosenPlace | null>(null);
  const place = chosen ?? (stored === null ? null : { ...stored, altitude: null });
  const saving = useSaving(() => undefined);
  return (
    <StepFrame
      step="place"
      title={t('simpleApp.setup.placeTitle')}
      lead={t('simpleApp.setup.placeText')}
      onBack={null}
      footer={
        <>
          {place === null && (
            <button type="button" className="sm-link" onClick={onSkip}>
              {t('simpleApp.setup.skip')}
            </button>
          )}
          <ContinueButton disabled={place === null} busy={saving.busy} onPress={() => void saving.run(() => onSave(chosen))} />
        </>
      }
    >
      <PlaceFields place={place} onChange={setChosen} />
      <FailureNote failure={saving.failure} />
    </StepFrame>
  );
}

function SatelliteStep({
  place,
  stored,
  onSetPlace,
  onSave,
}: {
  readonly place: Place | null;
  readonly stored: string | null;
  readonly onSetPlace: () => void;
  readonly onSave: (id: string) => Promise<void>;
}) {
  const { t } = useI18n();
  const offer = useOffer(useStation().services.api, place);
  const [chosen, setChosen] = useState(stored);
  const [leaving, setLeaving] = useState(false);
  const saving = useSaving(() => undefined);
  const { offered, best } = offer.data?.offer ?? { offered: [], best: null };
  const idOf = (candidate: (typeof offered)[number]) => candidate.choice.view.profile.id;
  // A satellite chosen for another place may not be in this sky.
  const selected = offered.some((candidate) => idOf(candidate) === chosen) ? chosen : best === null ? null : idOf(best);
  return (
    <StepFrame
      step="satellite"
      title={t('simpleApp.setup.satelliteTitle')}
      lead={best === null ? null : t('simpleApp.setup.satelliteText')}
      onBack={onSetPlace}
      footer={
        <>
          {/* Nothing can be received here: the Advanced mode is the only way on. */}
          {offer.status === 'success' && offered.length === 0 && (
            <button
              type="button"
              className="sm-link"
              onClick={() => {
                setLeaving(true);
              }}
            >
              {t('simpleApp.advanced.title')}
            </button>
          )}
          <ContinueButton
            disabled={selected === null}
            busy={saving.busy}
            onPress={() => {
              if (selected !== null) void saving.run(() => onSave(selected));
            }}
          />
        </>
      }
    >
      <RequestNote request={offer} />
      {offer.data !== null && (
        <SatelliteFields offer={offer.data.offer} chosen={selected} hasPlace={place !== null} onChoose={setChosen} onSetPlace={onSetPlace} />
      )}
      <FailureNote failure={saving.failure} />
      {leaving && (
        <AdvancedSheet
          onClose={() => {
            setLeaving(false);
          }}
        />
      )}
    </StepFrame>
  );
}

function ReceiverStep({
  place,
  satellite,
  onBack,
  current,
}: {
  readonly place: Place | null;
  readonly satellite: string | null;
  readonly onBack: () => void;
  readonly current: () => Promise<ConfigDocument>;
}) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const { services, pipelines } = useStation();
  const { api } = services;
  const offer = useOffer(api, place);
  const choice = offer.data?.choices.find((candidate) => candidate.view.profile.id === satellite) ?? null;
  const [chosen, setChosen] = useState<string | null>(null);
  const [bias, setBias] = useState(false);
  const [asking, setAsking] = useState(false);
  const [refusal, setRefusal] = useState<ReceiverRefusal | null>(null);
  const receivers = useReceivers(chosen);
  const { selected } = receivers;
  const hasBias = useReceiverCapabilities(selected?.id ?? null, selected, true).data?.capabilities?.biasTee.supported ?? null;
  const biasOn = bias && hasBias === true;
  const saving = useSaving(() => {
    if (pipelines.status !== 'error') pipelines.reload();
    void navigate(SIMPLE_ANTENNA, { replace: true });
  });
  const use = () => {
    if (selected === null || choice === null) return;
    setRefusal(null);
    void saving.run(async () => {
      const answer = await applyReceiver(api, await current(), { device: selected, choice, reception: null, biasTee: biasOn });
      setRefusal(answer);
      if (answer !== null) throw new RefusedReceiver();
    });
  };
  return (
    <StepFrame
      step="receiver"
      title={t('simpleApp.setup.receiverTitle')}
      lead={selected === null ? t('simpleApp.setup.receiverText') : null}
      onBack={onBack}
      footer={<ContinueButton disabled={selected === null || choice === null} busy={saving.busy} onPress={use} />}
    >
      <ReceiverFields
        receivers={receivers}
        onChoose={(id) => {
          setChosen(id);
          // The choice was made for the other receiver.
          setBias(false);
          setRefusal(null);
        }}
      />
      {selected !== null && (
        <>
          <div className="sm-box">
            <SimpleSwitch
              label={t('simpleApp.bias.title')}
              help={t(hasBias === false ? 'simpleApp.bias.unsupported' : 'simpleApp.bias.help')}
              state={t(biasOn ? 'simpleApp.bias.on' : 'simpleApp.bias.off')}
              on={biasOn}
              disabled={hasBias !== true}
              onPress={() => {
                if (biasOn) setBias(false);
                else setAsking(true);
              }}
            />
          </div>
          <p className="sm-muted">{t('simpleApp.setup.biasUnsure')}</p>
        </>
      )}
      {offer.status === 'error' && <RequestNote request={offer} />}
      {refusal !== null ? (
        <SimpleNote tone="bad" icon="warning" title={t(`simpleApp.receiver.refusal.${refusal}Title`)} alert>
          {t(`simpleApp.receiver.refusal.${refusal}Text`)}
        </SimpleNote>
      ) : (
        <FailureNote failure={saving.failure} />
      )}
      {asking && (
        <BiasSheet
          onClose={() => {
            setAsking(false);
          }}
          onTurnOn={() => {
            setBias(true);
          }}
        />
      )}
    </StepFrame>
  );
}

/** While the station answers, and when it does not. */
function RequestNote({ request }: { readonly request: { readonly status: 'loading' | 'success' | 'error'; readonly data: unknown; readonly reload: () => void } }) {
  const { t } = useI18n();
  if (request.status === 'error')
    return (
      <SimpleNote
        tone="bad"
        icon="warning"
        title={t('simpleApp.failure.title')}
        action={
          <button type="button" className="sm-btn" onClick={request.reload}>
            {t('simpleApp.tryAgain')}
          </button>
        }
      >
        {t('simpleApp.failure.noAnswer')}
      </SimpleNote>
    );
  return request.data === null ? (
    <p role="status" aria-busy="true">
      {t('simpleApp.loading')}
    </p>
  ) : null;
}
