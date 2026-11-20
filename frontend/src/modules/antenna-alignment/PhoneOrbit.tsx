// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { OrbitalFetch, Pointing } from '../../api/types';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useCommand } from '../spectrum/useCommand';
import { useOrbitText } from './OrbitReports';

export type PhoneOrbitApi = Pick<ApiClient, 'refreshOrbital'>;

interface Props {
  readonly api: PhoneOrbitApi;
  readonly pointing: Pointing | null;
  readonly fetch: OrbitalFetch;
  /** Called after a refresh (also a refused one), so the elements and the angles are read again. */
  readonly onRefreshed: () => void;
  readonly onOpenOrbit: () => void;
}

/**
 * The orbital data of the phone alignment (task 259): the age of the elements the angles use, or the statement that the
 * nominal longitude of the profile is used, and the refresh of task 110, which runs only when the operator enabled the
 * network policy; otherwise the page says so and points to the file upload of the Orbit tab.
 */
export function PhoneOrbit({ api, pointing, fetch: fetchState, onRefreshed, onOpenOrbit }: Props) {
  const i18n = useI18n();
  const { t } = i18n;
  const orbit = useOrbitText();
  const refresh = useCommand(() => api.refreshOrbital());
  const running = fetchState.running || refresh.pending;
  const blocked: 'unavailable' | 'off' | 'running' | null = !fetchState.available ? 'unavailable' : !fetchState.enabled ? 'off' : running ? 'running' : null;
  const blockedKeys: Record<'unavailable' | 'off' | 'running', TranslationKey> = {
    unavailable: 'antennaAlignment.orbit.refresh.reasonUnavailable',
    off: 'antennaAlignment.orbit.refresh.reasonOff',
    running: 'antennaAlignment.orbit.refresh.reasonRunning',
  };
  const failure = refresh.error === null ? null : presentApiError(refresh.error, i18n);
  const elements = pointing?.position.elements ?? null;
  const nominal = pointing !== null && pointing.position.source === 'nominal';

  const start = () => {
    void refresh.run().then(() => {
      onRefreshed();
    });
  };

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.phone.orbit.title')} />
      <CardBody>
        {elements !== null && (
          <p data-testid="phone-orbit-age">
            {t('antennaAlignment.phone.orbit.age', { age: orbit.age(elements.ageSeconds) })}{' '}
            {elements.ageState === 'warning' ? (
              <StateBadge state="Warning" reason={t('antennaAlignment.pointing.age.old', { days: elements.warnAfterDays })} />
            ) : (
              <Badge tone="success">{t('antennaAlignment.pointing.age.freshBadge')}</Badge>
            )}
          </p>
        )}
        {nominal && (
          <p data-testid="phone-orbit-nominal">
            <StateBadge state="Warning" reason={t('antennaAlignment.phone.orbit.nominal')} />
          </p>
        )}
        {pointing === null && <p className="field-note">{t('antennaAlignment.phone.orbit.noAngles')}</p>}
        <Can permission="satellites.manage">
          <div className="form-actions">
            <Button variant="secondary" disabled={blocked !== null} aria-describedby={blocked === null ? undefined : 'phone-orbit-reason'} onClick={start}>
              {refresh.pending ? t('antennaAlignment.orbit.refresh.refreshing') : t('antennaAlignment.phone.orbit.update')}
            </Button>
            <Button variant="secondary" onClick={onOpenOrbit}>
              {t('antennaAlignment.phone.orbit.upload')}
            </Button>
          </div>
        </Can>
        {blocked !== null && (
          <p id="phone-orbit-reason" className="field-note" data-testid="phone-orbit-reason">
            {t(blockedKeys[blocked])}
          </p>
        )}
        {failure !== null && (
          <Alert tone="error" title={t('antennaAlignment.orbit.refresh.failedTitle')}>
            {failure.message}
          </Alert>
        )}
      </CardBody>
    </Card>
  );
}
