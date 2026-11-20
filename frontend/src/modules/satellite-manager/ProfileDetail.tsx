// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type { SatelliteProfileView, Verified } from '../../api/types';
import { Can } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { StatusBadge } from './StatusBadge';

/** The source and the date of a verified value, always shown with it. */
function Provenance({ verified }: { readonly verified: Verified<unknown> }) {
  const { t } = useI18n();
  return (
    <span className="satellite-provenance">
      {t('satellites.source')}: {verified.source} · {t('satellites.verifiedOn')}: {verified.verifiedOn}
    </span>
  );
}

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="satellite-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

interface ProfileDetailProps {
  readonly view: SatelliteProfileView;
  /** Pipeline the selection button applies to. */
  readonly pipelineId: string;
  readonly busy: boolean;
  readonly onSelect: () => void;
}

/**
 * One profile in full: the verified values with their sources and dates, and the transmissions
 * with the frequency in effect (an operator override is identified and shown next to the verified
 * value).
 */
export function ProfileDetail({ view, pipelineId, busy, onSelect }: ProfileDetailProps) {
  const { t, formatNumber } = useI18n();
  const { profile } = view;
  const selectedHere = view.selectedBy.includes(pipelineId);
  const megahertz = (hz: number) =>
    t('satellites.megahertz', { value: formatNumber(hz / 1_000_000, { maximumFractionDigits: 6 }) });

  return (
    <Card>
      <CardHeader
        title={t('satellites.detailTitle', { name: profile.name })}
        subtitle={profile.id}
        actions={
          <Can permission="satellites.manage">
            <Button variant="primary" disabled={selectedHere || busy} onClick={onSelect}>
              {t('satellites.select')}
            </Button>
          </Can>
        }
      />
      <CardBody>
        {profile.synthetic && (
          <p>
            <Badge tone="attention">{t('satellites.synthetic')}</Badge>
          </p>
        )}
        {selectedHere && <p>{t('satellites.selectedHere', { id: pipelineId })}</p>}
        <dl className="satellite-facts">
          <Fact label={t('satellites.operator')}>{profile.operator}</Fact>
          <Fact label={t('satellites.profileVersion')}>{profile.profileVersion}</Fact>
          {profile.orbit.type === 'geostationary' ? (
            <>
              <Fact label={t('satellites.orbit')}>{t('satellites.geostationary')}</Fact>
              <Fact label={t('satellites.longitude')}>
                {t('satellites.degrees', {
                  value: formatNumber(profile.orbit.longitudeDegrees.value, { maximumFractionDigits: 4 }),
                })}
                <Provenance verified={profile.orbit.longitudeDegrees} />
              </Fact>
            </>
          ) : (
            <>
              <Fact label={t('satellites.orbit')}>{t('satellites.otherOrbit')}</Fact>
              <Fact label={t('satellites.orbitalData')}>
                {profile.orbit.orbitalDataReference.value}
                <Provenance verified={profile.orbit.orbitalDataReference} />
              </Fact>
            </>
          )}
          <Fact label={t('satellites.statusLabel')}>
            <StatusBadge status={profile.status.value} />
            <Provenance verified={profile.status} />
          </Fact>
        </dl>
        <h3 className="satellite-subtitle">{t('satellites.transmissions')}</h3>
        <div className="satellite-table-wrap" tabIndex={0}>
          <table className="satellite-table">
            <thead>
              <tr>
                <th scope="col">{t('satellites.transmission')}</th>
                <th scope="col">{t('satellites.plugin')}</th>
                <th scope="col">{t('satellites.frequency')}</th>
                <th scope="col">{t('satellites.polarization')}</th>
                <th scope="col">{t('satellites.symbolRate')}</th>
                <th scope="col">{t('satellites.verified')}</th>
              </tr>
            </thead>
            <tbody>
              {profile.transmissions.map((transmission) => {
                const effective = view.effectiveTransmissions.find((item) => item.id === transmission.id);
                const overridden = effective?.overridden === true;
                return (
                  <tr key={transmission.id}>
                    <th scope="row">{transmission.id}</th>
                    <td>{transmission.plugin}</td>
                    <td>
                      {megahertz(effective?.frequencyHz ?? transmission.frequencyHz.value)}
                      {overridden && (
                        <>
                          {' '}
                          <Badge tone="attention">{t('satellites.override')}</Badge>
                          <span className="satellite-provenance">
                            {t('satellites.verifiedFrequency', { frequency: megahertz(transmission.frequencyHz.value) })}
                          </span>
                        </>
                      )}
                    </td>
                    <td>
                      {t(`satellites.polarizations.${transmission.polarization}` as TranslationKey)}
                    </td>
                    <td>{transmission.symbolRateReference ?? t('satellites.noSymbolRate')}</td>
                    <td>
                      <Provenance verified={transmission.frequencyHz} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </CardBody>
    </Card>
  );
}
