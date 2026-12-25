// SPDX-License-Identifier: GPL-3.0-or-later

import { Link, Navigate, useNavigate, useSearchParams } from 'react-router';

import { useI18n } from '../../i18n/useI18n';
import { FIRST_RUN_TOTAL } from '../first-run/firstRunStep';
import { SimpleIcon } from '../icons';
import { FIRST_RUN_QUERY, LATER_QUERY, SIMPLE_ALIGN, SIMPLE_HOME } from '../place';
import { QuestionFrame } from '../QuestionFrame';
import { useStation } from '../useStation';
import { StageList, WaitingEarth } from './Earth';
import { ColourNote, useStage } from './firstPicture';
import { usePictures } from './usePictures';

/** The last step of the first run: what the station is doing until its first picture. */
export function FirstPicturePage() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const { signal } = useStation();
  const { data, now } = usePictures('today');
  const stage = useStage(signal, now);
  const received = signal === 'good' || signal === 'weak';
  // The picture arrived while the person waited here.
  if (data !== null && data.newest !== null) return <Navigate to={SIMPLE_HOME} replace />;

  const align = `${SIMPLE_ALIGN}?${FIRST_RUN_QUERY}=1`;
  const frame = {
    step: { number: FIRST_RUN_TOTAL, total: FIRST_RUN_TOTAL },
    onBack: () => void navigate(align),
    footer: (
      <Link className="sm-btn sm-primary" to={SIMPLE_HOME}>
        {t('simpleApp.pictures.goToImages')}
      </Link>
    ),
  };
  if (search.has(LATER_QUERY) && !received)
    return (
      <QuestionFrame {...frame} title={t('simpleApp.pictures.laterTitle')} lead={t('simpleApp.pictures.laterText')}>
        <Link className="sm-btn" to={align}>
          <SimpleIcon name="antenna" />
          <span>{t('simpleApp.pictures.pointNow')}</span>
        </Link>
        <ColourNote />
      </QuestionFrame>
    );
  return (
    <QuestionFrame {...frame} title={t('simpleApp.pictures.waitTitle')} lead={null} centred>
      <div className="sm-first">
        <WaitingEarth />
        <StageList stage={stage} />
      </div>
      <p className="sm-muted sm-centred">{t('simpleApp.pictures.long')}</p>
      <ColourNote />
    </QuestionFrame>
  );
}
