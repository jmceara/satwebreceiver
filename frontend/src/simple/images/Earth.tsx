// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import type { Stage } from './pictures';

/** A picture that the station is still preparing answers later. */
/** Asked again soon at first, then every 4 s: about five minutes in all. */
const TRIES = 75;
const delayOf = (times: number) => Math.min(4_000, 1_000 * 2 ** times);

/** The Earth of one picture. While the picture is not there, only its place is drawn. */
export function Earth({ src, alt = '', lazy = false, onShown }: { readonly src: string; readonly alt?: string; readonly lazy?: boolean; readonly onShown?: () => void }) {
  const [failed, setFailed] = useState<{ readonly src: string; readonly times: number; readonly waiting: boolean }>({ src, times: 0, waiting: false });
  const { times, waiting } = failed.src === src ? failed : { times: 0, waiting: false };
  useEffect(() => {
    if (!waiting || times >= TRIES) return undefined;
    const timer = setTimeout(() => {
      setFailed({ src, times, waiting: false });
    }, delayOf(times));
    return () => {
      clearTimeout(timer);
    };
  }, [src, times, waiting]);
  if (waiting) return <WaitingEarth />;
  return (
    <img
      className="sm-disc"
      src={times === 0 ? src : `${src}${src.includes('?') ? '&' : '?'}retry=${String(times)}`}
      alt={alt}
      loading={lazy ? 'lazy' : undefined}
      onLoad={onShown}
      onError={() => {
        setFailed({ src, times: times + 1, waiting: true });
      }}
    />
  );
}

/** A picture that says it is loading until it is on the screen: never the one shown before it. */
export function ArrivingEarth({ src }: { readonly src: string }) {
  const { t } = useI18n();
  const [shown, setShown] = useState<string | null>(null);
  return (
    <span className={`sm-arriving${shown === src ? '' : ' sm-arriving-now'}`}>
      <Earth
        key={src}
        src={src}
        onShown={() => {
          setShown(src);
        }}
      />
      {shown !== src && (
        <span className="sm-arriving-note" role="status">
          <WaitingEarth />
          <span>{t('simpleApp.loading')}</span>
        </span>
      )}
    </span>
  );
}

/** The place of a picture that did not arrive: never a picture of something else. */
export function WaitingEarth() {
  return (
    <svg className="sm-disc sm-disc-waiting" aria-hidden="true">
      <circle cx="50%" cy="50%" />
    </svg>
  );
}

const STAGES: readonly Stage[] = ['searching', 'receiving', 'making'];

/** The way to the first picture, in three plain steps. */
export function StageList({ stage }: { readonly stage: Stage }) {
  const { t } = useI18n();
  const now = STAGES.indexOf(stage);
  return (
    <ol className="sm-stages">
      {STAGES.map((name, index) => {
        const state = index < now ? 'done' : index === now ? 'now' : 'later';
        return (
          <li key={name} className={`sm-stage-${state}`}>
            <SimpleIcon name={state === 'done' ? 'checkCircle' : state === 'now' ? 'working' : 'waiting'} />
            <div>
              <b>{name !== 'making' && state === 'done' ? t(`simpleApp.pictures.stage.${name}Done`) : t(`simpleApp.pictures.stage.${name}`)}</b>
              {name !== 'searching' && state === 'now' && <small>{t(`simpleApp.pictures.stage.${name}Help`)}</small>}
            </div>
            <span className="visually-hidden">{t(`simpleApp.pictures.stage.${state}`)}</span>
          </li>
        );
      })}
    </ol>
  );
}
