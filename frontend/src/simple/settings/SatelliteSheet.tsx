// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useId, useState } from 'react';

import { useRequest } from '../../api/useRequest';
import { thumbnailUrl } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import { SimpleNote } from '../pieces';
import { SimpleSheet } from '../SimpleSheet';
import { useStation } from '../useStation';
import { lastPictures } from './pictureTime';
import { shortName, type OfferedSatellite, type SatelliteOffer } from './satelliteOffer';
import type { SatelliteChoice } from '../../modules/configuration/simpleSetup';
import { FailureNote, useSaving } from './useSaving';

/** The satellites with a sentence of their own about what they show. */
const SHOWS = ['goes-19', 'goes-18'] as const;
const isDescribed = (id: string): id is (typeof SHOWS)[number] => (SHOWS as readonly string[]).includes(id);

/** All the satellites: the ones that can be chosen, the best one first, and the others with the reason. */
export function SatelliteSheet({
  offer,
  current,
  hasPlace,
  onSetPlace,
  onSave,
  onClose,
  onSaved,
}: {
  readonly offer: SatelliteOffer;
  /** The satellite of the station now. */
  readonly current: string | null;
  readonly hasPlace: boolean;
  readonly onSetPlace: () => void;
  readonly onSave: (choice: SatelliteChoice) => Promise<void>;
  readonly onClose: () => void;
  readonly onSaved: () => void;
}) {
  const { t } = useI18n();
  const { offered, best } = offer;
  const [chosen, setChosen] = useState(current ?? best?.choice.view.profile.id ?? null);
  const saving = useSaving(onSaved);
  const selected = offered.find((candidate) => candidate.choice.view.profile.id === chosen) ?? null;
  const changes = selected !== null && chosen !== current;

  return (
    <SimpleSheet
      title={t('simpleApp.satellite.title')}
      onClose={onClose}
      footer={
        <button
          type="button"
          className="sm-btn sm-primary"
          disabled={selected === null || saving.busy}
          onClick={() => {
            if (selected === null) return;
            if (changes) void saving.run(() => onSave(selected.choice));
            else onClose();
          }}
        >
          {t(changes ? (current === null ? 'simpleApp.satellite.use' : 'simpleApp.satellite.change') : 'simpleApp.satellite.keep')}
        </button>
      }
    >
      <SatelliteFields offer={offer} chosen={chosen} hasPlace={hasPlace} onChoose={setChosen} onSetPlace={onSetPlace} />
      {changes && current !== null && (
        <SimpleNote tone="info" icon="info" title={t('simpleApp.satellite.pointAgainTitle')}>
          {t('simpleApp.satellite.pointAgainText')}
        </SimpleNote>
      )}
      <FailureNote failure={saving.failure} />
    </SimpleSheet>
  );
}

/** The satellites themselves, in the first run and in *Settings*. */
export function SatelliteFields({
  offer: { offered, refused, best },
  chosen,
  hasPlace,
  onChoose,
  onSetPlace,
}: {
  readonly offer: SatelliteOffer;
  readonly chosen: string | null;
  readonly hasPlace: boolean;
  readonly onChoose: (id: string) => void;
  readonly onSetPlace: () => void;
}) {
  const { t } = useI18n();
  const name = useId();

  const card = (satellite: OfferedSatellite) => {
    const { profile } = satellite.choice.view;
    const isBest = satellite === best;
    const sentences = [
      ...(isBest ? [t(offered.length > 1 ? 'simpleApp.satellite.highest' : 'simpleApp.satellite.only')] : []),
      ...(isDescribed(profile.id) ? [t(`simpleApp.satellite.shows.${profile.id}`)] : []),
      ...(satellite.needsClearHorizon ? [t('simpleApp.satellite.low')] : []),
    ];
    return (
      <label key={profile.id} className={isBest ? 'sm-choice sm-best' : 'sm-choice'}>
        <input
          type="radio"
          name={name}
          value={profile.id}
          checked={chosen === profile.id}
          onChange={() => {
            onChoose(profile.id);
          }}
        />
        <div>
          {isBest && (
            <span className="sm-tag">
              <SimpleIcon name="check" />
              {t('simpleApp.satellite.best')}
            </span>
          )}
          <b>{shortName(satellite.choice.view)}</b>
          <p>{sentences.join(' ')}</p>
        </div>
        {isBest && <LastPicture satellite={profile.id} />}
      </label>
    );
  };

  const others = best === null ? offered : offered.filter((candidate) => candidate !== best);
  return (
    <>
      {!hasPlace && (
        <SimpleNote
          tone="warn"
          icon="pin"
          title={t('simpleApp.satellite.noPlaceTitle')}
          action={
            <button type="button" className="sm-btn" onClick={onSetPlace}>
              {t('simpleApp.satellite.setPlace')}
            </button>
          }
        >
          {t('simpleApp.satellite.noPlaceText')}
        </SimpleNote>
      )}
      {hasPlace && offered.length === 0 && (
        <SimpleNote
          tone="warn"
          icon="warning"
          title={t('simpleApp.satellite.noneTitle')}
          action={
            <button type="button" className="sm-btn" onClick={onSetPlace}>
              {t('simpleApp.satellite.checkPlace')}
            </button>
          }
        >
          {t('simpleApp.satellite.noneText')}
        </SimpleNote>
      )}
      {best !== null && (
        <fieldset className="sm-group">
          <legend className="visually-hidden">{t('simpleApp.satellite.canReceive')}</legend>
          {card(best)}
          {others.length > 0 && <div className="sm-group-title sm-also">{t('simpleApp.satellite.also')}</div>}
          {others.map(card)}
        </fieldset>
      )}
      {best === null && offered.length > 0 && (
        <fieldset className="sm-group">
          <legend>{t('simpleApp.satellite.depends')}</legend>
          {others.map(card)}
        </fieldset>
      )}
      {refused.length > 0 && (
        <div>
          <h2 className="sm-group-title">{t('simpleApp.satellite.cannotTitle')}</h2>
          <ul className="sm-refused">
            {refused.map(({ view, reason }) => (
              <li key={view.profile.id}>
                <SimpleIcon name="no" />
                <div>
                  {view.profile.id === 'jcsat-2b' ? (
                    <b>
                      {t('simpleApp.satellite.himawari')} <span className="sm-muted">{t('simpleApp.satellite.himawariThrough')}</span>
                    </b>
                  ) : (
                    <b>{shortName(view)}</b>
                  )}
                  <span className="sm-why">{t(`simpleApp.satellite.why.${reason}`)}</span>
                  <p>{t(`simpleApp.satellite.because.${reason}`)}</p>
                </div>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}

/** The last picture the station has of the satellite; nothing until there is one. */
function LastPicture({ satellite }: { readonly satellite: string }) {
  const { services } = useStation();
  const [broken, setBroken] = useState(false);
  const load = useCallback((signal: AbortSignal) => lastPictures(services.api, signal), [services.api]);
  const picture = useRequest(load).data?.find((candidate) => candidate.satellite === satellite);
  if (picture === undefined || broken) return null;
  return (
    <img
      className="sm-earth"
      src={thumbnailUrl(picture.id)}
      alt=""
      onError={() => {
        setBroken(true);
      }}
    />
  );
}
