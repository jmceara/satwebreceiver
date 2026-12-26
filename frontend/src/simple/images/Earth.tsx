// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { ProgressPicture } from '../../components/ProgressPicture';

import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import type { Stage } from './pictures';

/** The Earth of one picture: its place and how much has arrived until it is on the screen, never another picture. */
export function Earth({ src, alt = '', lazy = false }: { readonly src: string; readonly alt?: string; readonly lazy?: boolean }) {
  const [failed, setFailed] = useState<string | null>(null);
  if (failed === src) return <WaitingEarth />;
  return (
    <ProgressPicture
      key={src}
      className="sm-disc"
      noteClassName="sm-disc"
      src={src}
      alt={alt}
      lazy={lazy}
      placeholder={<WaitingEarth />}
      onError={() => {
        setFailed(src);
      }}
    />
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
