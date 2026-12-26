// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useState, type ReactNode } from 'react';
import { Link } from 'react-router';

import { cardUrl } from '../../api/products';
import type { ProductItem } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { thumbnailUrl } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import { PICTURE_TYPES, shownTypes, type PictureType, type PictureTypeId } from '../pictureTypes';
import { SimpleNote } from '../pieces';
import { SIMPLE_ALIGN, SIMPLE_ANTENNA, SIMPLE_SETTINGS } from '../place';
import { bytesPerDay, diskSpace, lastPictures } from '../settings/pictureTime';
import { useStation } from '../useStation';
import { MOST_FRAMES, MotionControls, MotionPicture, useMotion } from './DayInMotion';
import { DownloadLink, OriginalNote, useDownload } from './DownloadPicture';
import { Earth, StageList, WaitingEarth } from './Earth';
import { PictureClock } from './PictureClock';
import { ColourNote, useStage } from './firstPicture';
import { clockOf, dayRange, daysLeft, evenly, hoursSince, isNight, isOld, minutesSince, missingBetween, type Day, type Span } from './pictures';
import { PictureViewer } from './PictureViewer';
import { ShareSheet } from './ShareSheet';
import { useLongitude, usePictures, useSpanFrames } from './usePictures';

/** Two rows on a wide screen, four on a phone, as the mockup draws; the rest of the day is one press away. */
const FIRST_SHOWN = 12;

/** *Images*, the home of the Simple mode: the Earth in the newest picture and the hours before it. */
export function ImagesPage() {
  const { t } = useI18n();
  const [day, setDay] = useState<Day>('today');
  // The animation open: its period, and when it was opened.
  const [playing, setPlaying] = useState<{ readonly span: Span; readonly at: number } | null>(null);
  const [viewed, setViewed] = useState<ProductItem | null>(null);
  const [sharing, setSharing] = useState<ProductItem | null>(null);
  const { services } = useStation();
  const { api } = services;
  const config = useRequest(useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]));
  const types = shownTypes(config.data);
  const [picked, setPicked] = useState<PictureTypeId>('colour');
  const type: PictureType = types.find((candidate) => candidate.id === picked) ?? types[0] ?? PICTURE_TYPES[0];
  const { data, status, now, reload } = usePictures(day, type.rules);
  const longitude = useLongitude(data?.newest?.satellite ?? null);

  if (data === null)
    return (
      <div className="sm-pictures">
        <h1 tabIndex={-1} className="visually-hidden">
          {t('simpleApp.images')}
        </h1>
        {status === 'error' ? (
          <SimpleNote
            tone="bad"
            icon="warning"
            title={t('simpleApp.pictures.failed')}
            action={
              <button type="button" className="sm-btn" onClick={reload}>
                {t('simpleApp.tryAgain')}
              </button>
            }
          />
        ) : (
          <p role="status" aria-busy="true">
            {t('simpleApp.loading')}
          </p>
        )}
      </div>
    );
  const { newest, today, chosen } = data;
  const kinds = types.length > 1 && (
    <div className="sm-kinds" role="group" aria-label={t('simpleApp.types.group')}>
      {types.map((candidate) => (
        <button
          key={candidate.id}
          type="button"
          aria-pressed={candidate.id === type.id}
          onClick={() => {
            setPicked(candidate.id);
            setViewed(null);
          }}
        >
          {t(`simpleApp.types.short.${candidate.id}`)}
        </button>
      ))}
    </div>
  );
  // The answer is still the one of the type chosen before: nothing of it is shown under the new name.
  if (data.made !== type.rules.join(','))
    return (
      <>
        {kinds}
        <div className="sm-pictures">
          <h1 tabIndex={-1}>{t(`simpleApp.types.name.${type.id}`)}</h1>
          <p role="status" aria-busy="true">
            {t('simpleApp.loading')}
          </p>
          <WaitingEarth />
        </div>
      </>
    );
  if (newest === null)
    return type.id === 'colour' ? (
      <>
        {kinds}
        <BeforeTheFirst look={now} />
      </>
    ) : (
      <>
        {kinds}
        <div className="sm-pictures">
          <h1 tabIndex={-1}>{t(`simpleApp.types.name.${type.id}`)}</h1>
          <p>{t('simpleApp.types.none')}</p>
        </div>
      </>
    );

  const range = dayRange(now, day);
  const inDay = (picture: ProductItem, which: Day) => {
    const { from, to } = dayRange(now, which);
    return picture.time >= from && picture.time < to;
  };
  const dayOf = (picture: ProductItem): Day | null => (inDay(picture, 'today') ? 'today' : inDay(picture, 'yesterday') ? 'yesterday' : null);
  // Every picture that the arrows of the viewer go through: the day of the one shown.
  const around = viewed === null ? [] : dayOf(viewed) === 'today' ? today : data.day === dayOf(viewed) ? chosen : [viewed];
  const earlier = data.day === day ? [...chosen].reverse().filter(({ id }) => id !== newest.id) : null;
  return (
    <>
      {kinds}
      <Banner now={now} />
      {playing === null ? (
        <Newest
          picture={newest}
          type={type}
          now={now}
          night={longitude !== null && isNight(newest.time, longitude)}
          onPlay={() => {
            setPlaying({ span: 'today', at: now });
          }}
          onView={() => {
            setViewed(newest);
          }}
          onShare={() => {
            setSharing(newest);
          }}
        />
      ) : (
        <InMotion
          key={`${playing.span}|${type.id}`}
          span={playing.span}
          at={playing.at}
          rules={type.rules}
          satellite={newest.satellite}
          onSpan={(span) => {
            setPlaying({ span, at: now });
          }}
          onEnd={() => {
            setPlaying(null);
          }}
        />
      )}
      <section className="sm-pictures">
        <div className="sm-pictures-head">
          <h2>{t('simpleApp.pictures.earlier')}</h2>
          <div className="sm-pill" role="group" aria-label={t('simpleApp.pictures.day')}>
            {(['today', 'yesterday'] as const).map((which) => (
              <button
                key={which}
                type="button"
                aria-pressed={day === which}
                onClick={() => {
                  setDay(which);
                }}
              >
                {t(`simpleApp.pictures.${which}`)}
              </button>
            ))}
          </div>
        </div>
        {earlier === null ? (
          <p role="status" aria-busy="true">
            {t('simpleApp.loading')}
          </p>
        ) : (
          <Earlier key={range.from} pictures={earlier} newest={inDay(newest, day) ? newest : null} longitude={longitude} onView={setViewed} />
        )}
      </section>
      {viewed !== null && (
        <PictureViewer
          pictures={around}
          shown={viewed}
          day={dayOf(viewed)}
          inert={sharing !== null}
          onShow={setViewed}
          onShare={() => {
            setSharing(viewed);
          }}
          onClose={() => {
            setViewed(null);
          }}
        />
      )}
      {sharing !== null && (
        <ShareSheet
          picture={sharing}
          onClose={() => {
            setSharing(null);
          }}
        />
      )}
    </>
  );
}

function Hero({ picture, title, text, children, time }: { readonly picture: ReactNode; readonly title: string; readonly text: string; readonly children: ReactNode; /** When the picture shown was taken. */ readonly time?: string }) {
  return (
    <section className="sm-hero">
      {picture}
      <div className="sm-hero-info">
        <div>
          <h1 tabIndex={-1}>{title}</h1>
          <p className="sm-hero-sub">{text}</p>
          {time !== undefined && <PictureClock className="sm-clock" time={time} />}
        </div>
        {children}
      </div>
    </section>
  );
}

function Newest({
  picture,
  type,
  now,
  night,
  onPlay,
  onView,
  onShare,
}: {
  readonly picture: ProductItem;
  readonly type: PictureType;
  readonly now: number;
  readonly night: boolean;
  readonly onPlay: () => void;
  readonly onView: () => void;
  readonly onShare: () => void;
  /** When the picture shown was taken. */
  readonly time?: string;
}) {
  const { t } = useI18n();
  const { signal } = useStation();
  const download = useDownload(picture);
  const time = clockOf(picture.time);
  const old = signal === 'none' || signal === 'unplugged' || isOld(picture.time, now);
  const minutes = minutesSince(picture.indexedAt, now);
  const hours = hoursSince(picture.time, now);
  const text = old
    ? hours >= 24
      ? t('simpleApp.pictures.lastDays', { count: Math.floor(hours / 24) })
      : t('simpleApp.pictures.last')
    : night && type.id === 'colour'
      ? t('simpleApp.pictures.night', { time })
      : minutes < 1
        ? t('simpleApp.pictures.arrivedNow', { time })
        : t('simpleApp.pictures.arrived', { time, count: minutes });
  const told = type.id === 'colour' || old ? text : `${text} ${t(`simpleApp.types.help.${type.id}`)}`;
  return (
    <Hero
      title={type.id !== 'colour' ? t(`simpleApp.types.now.${type.id}`) : old ? t('simpleApp.pictures.earthAt', { time }) : t('simpleApp.pictures.earthNow')}
      text={told}
      time={picture.time}
      picture={
        <button type="button" className="sm-hero-picture" aria-label={t('simpleApp.pictures.openFull')} onClick={onView}>
          <Earth key={picture.id} src={cardUrl(picture.id)} />
        </button>
      }
    >
      <div className="sm-actions">
        <button type="button" className="sm-btn sm-primary" onClick={onPlay}>
          <SimpleIcon name="play" />
          <span>{t('simpleApp.pictures.watch')}</span>
        </button>
        <DownloadLink className="sm-btn" download={download}>
          <SimpleIcon name="download" />
          <span>{t('simpleApp.pictures.download')}</span>
        </DownloadLink>
        <button type="button" className="sm-btn" onClick={onShare}>
          <SimpleIcon name="share" />
          <span>{t('simpleApp.pictures.share')}</span>
        </button>
        <button type="button" className="sm-btn" onClick={onView}>
          <SimpleIcon name="full" />
          <span>{t('simpleApp.pictures.full')}</span>
        </button>
      </div>
      <OriginalNote className="sm-original" download={download} />
    </Hero>
  );
}

interface InMotionProps {
  readonly span: Span;
  readonly at: number;
  readonly rules: readonly string[];
  readonly satellite: string | null;
  readonly onSpan: (span: Span) => void;
  readonly onEnd: () => void;
}

/** The pictures of a period one after the other, of the type chosen above. */
function InMotion({ span, at, rules, satellite, onSpan, onEnd }: InMotionProps) {
  const { t } = useI18n();
  const { frames, status, reload } = useSpanFrames(span, rules, satellite, at);
  const shown = useMemo(() => (frames === null ? null : evenly(frames, MOST_FRAMES)), [frames]);
  const periods = (
    <div className="sm-pill" role="group" aria-label={t('simpleApp.pictures.period')}>
      {(['today', 'yesterday', 'all'] as const).map((which) => (
        <button
          key={which}
          type="button"
          aria-pressed={span === which}
          onClick={() => {
            onSpan(which);
          }}
        >
          {t(`simpleApp.pictures.${which}`)}
        </button>
      ))}
    </div>
  );
  if (shown !== null && shown.length > 1) return <Playing frames={shown} span={span} periods={periods} onEnd={onEnd} />;
  return (
    <Hero title={t(`simpleApp.pictures.motionTitle.${span}`)} text="" picture={<WaitingEarth />}>
      {periods}
      <p role="status">{status === 'error' ? t('simpleApp.pictures.failed') : shown === null ? t('simpleApp.loading') : t('simpleApp.pictures.motionTooFew')}</p>
      {status === 'error' && (
        <button type="button" className="sm-btn" onClick={reload}>
          {t('simpleApp.tryAgain')}
        </button>
      )}
      <button type="button" className="sm-link" onClick={onEnd}>
        {t('simpleApp.pictures.backToNewest')}
      </button>
    </Hero>
  );
}

function Playing({ frames, span, periods, onEnd }: { readonly frames: readonly ProductItem[]; readonly span: Span; readonly periods: ReactNode; readonly onEnd: () => void }) {
  const { t } = useI18n();
  const motion = useMotion(frames);
  // Gaps are told of a single day; over everything the pictures are a sample.
  const missing = span === 'all' ? 0 : frames.reduce((sum, frame, index) => sum + (index === 0 ? 0 : missingBetween(frames[index - 1]?.time ?? frame.time, frame.time)), 0);
  const about = t(span === 'all' ? 'simpleApp.pictures.motionAll' : 'simpleApp.pictures.motionText');
  return (
    <Hero
      title={t(`simpleApp.pictures.motionTitle.${span}`)}
      text={`${about}${missing === 0 ? '' : ` ${t('simpleApp.pictures.motionMissing', { count: missing })}`}`}
      picture={
        <div className="sm-hero-picture">
          <MotionPicture motion={motion} />
        </div>
      }
    >
      {periods}
      <MotionControls frames={frames} motion={motion} span={span} onEnd={onEnd} />
    </Hero>
  );
}

/** The pictures of a day, newest first; where some did not arrive, it says how many and between which hours. */
function Earlier({
  pictures,
  newest,
  longitude,
  onView,
}: {
  readonly pictures: readonly ProductItem[];
  /** The one drawn large, when it is of this day: a gap right below it counts too. */
  readonly newest: ProductItem | null;
  readonly longitude: number | null;
  readonly onView: (picture: ProductItem) => void;
}) {
  const { t } = useI18n();
  const [all, setAll] = useState(false);
  if (pictures.length === 0) return <p>{t('simpleApp.pictures.noneThisDay')}</p>;
  const shown = all ? pictures : pictures.slice(0, FIRST_SHOWN);
  return (
    <>
      <div className="sm-grid">
        {shown.map((picture, index) => {
          const later = index === 0 ? newest : (shown[index - 1] ?? null);
          const missing = later === null ? 0 : missingBetween(picture.time, later.time);
          const time = clockOf(picture.time);
          return [
            missing > 0 && later !== null && (
              <p key={`gap-${picture.id}`} className="sm-gap">
                {t('simpleApp.pictures.gap', { count: missing, from: time, to: clockOf(later.time) })}
              </p>
            ),
            <button
              key={picture.id}
              type="button"
              className="sm-thumb"
              onClick={() => {
                onView(picture);
              }}
            >
              <Earth src={thumbnailUrl(picture.id)} lazy />
              <span>
                {longitude !== null && <SimpleIcon name={isNight(picture.time, longitude) ? 'moon' : 'sun'} />}
                {time}
              </span>
            </button>,
          ];
        })}
      </div>
      {!all && pictures.length > FIRST_SHOWN && (
        <button
          type="button"
          className="sm-btn sm-more-pictures"
          onClick={() => {
            setAll(true);
          }}
        >
          {t('simpleApp.pictures.showAll', { count: pictures.length })}
        </button>
      )}
    </>
  );
}

/** What went wrong with the station, over the pictures: one thing, the one that stops the pictures first. */
function Banner({ now }: { readonly now: number }) {
  const { t } = useI18n();
  const { services, signal, lostAt } = useStation();
  const { api } = services;
  const seesDisk = useCan('monitor.view');
  const minute = Math.floor(now / 600_000);
  const disk = useRequest(
    useCallback(
      async (abort: AbortSignal) => {
        if (!seesDisk || minute === 0) return null;
        const space = diskSpace(await api.getMonitorSnapshot({ signal: abort }));
        if (space?.almostFull !== true) return null;
        return { days: daysLeft(space.availableBytes, bytesPerDay(await lastPictures(api, abort))) };
      },
      [api, minute, seesDisk],
    ),
  ).data;
  let note: ReactNode = null;
  if (signal === 'unplugged')
    note = (
      <SimpleNote tone="bad" icon="usb" title={t('simpleApp.pictures.unpluggedTitle')}>
        {t('simpleApp.pictures.unpluggedText')}
      </SimpleNote>
    );
  else if (signal === 'none')
    note = (
      <SimpleNote
        tone="bad"
        icon="signalNone"
        title={lostAt === null ? t('simpleApp.pictures.lostTitle') : t('simpleApp.pictures.lostSince', { time: clockOf(lostAt) })}
        action={
          <Link className="sm-btn" to={SIMPLE_ANTENNA}>
            {t('simpleApp.pictures.seeAntenna')}
          </Link>
        }
      >
        {t('simpleApp.pictures.lostText')}
      </SimpleNote>
    );
  else if (disk !== null)
    note = (
      <SimpleNote
        tone="warn"
        icon="disk"
        title={t('simpleApp.pictures.diskTitle')}
        action={
          <Link className="sm-btn" to={SIMPLE_SETTINGS} state={{ ask: 'keep' }}>
            {t('simpleApp.pictures.freeSpace')}
          </Link>
        }
      >
        {`${disk.days === null || disk.days < 1 ? t('simpleApp.pictures.diskLess') : t('simpleApp.pictures.diskDays', { count: disk.days })} ${t('simpleApp.pictures.diskAfter')}`}
      </SimpleNote>
    );
  return note === null ? null : <div className="sm-banner">{note}</div>;
}

/** *Images* while the station has no picture yet. */
function BeforeTheFirst({ look }: { readonly look: number }) {
  const { t } = useI18n();
  const { signal } = useStation();
  const stage = useStage(signal, look);
  const pointed = signal !== 'none' && signal !== 'unplugged';
  return (
    <>
      {signal === 'unplugged' && <Banner now={look} />}
      <div className="sm-banner">
        <ColourNote />
      </div>
      <Hero
        picture={<WaitingEarth />}
        title={t(signal === 'none' ? 'simpleApp.pictures.notPointedTitle' : signal === 'unplugged' ? 'simpleApp.pictures.noneYet' : 'simpleApp.pictures.comingTitle')}
        text={t(pointed ? 'simpleApp.pictures.long' : 'simpleApp.pictures.notPointedText')}
      >
        {pointed ? (
          <StageList stage={stage} />
        ) : (
          signal === 'none' && (
            <Link className="sm-btn sm-primary" to={SIMPLE_ALIGN}>
              <SimpleIcon name="antenna" />
              <span>{t('simpleApp.pictures.point')}</span>
            </Link>
          )
        )}
      </Hero>
    </>
  );
}
