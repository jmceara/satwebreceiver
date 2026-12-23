// SPDX-License-Identifier: GPL-3.0-or-later

import { presentStateReason } from '../../api/present';
import type { StateInfo, SystemInfo } from '../../api/types';
import type { Tone } from '../../components/Badge';
import { StatGrid, StatTile } from '../../components/StatTile';
import { StateBadge } from '../../components/StateBadge';
import { StaleMark, Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';

const STATE_TONES: Record<StateInfo['state'], Tone> = {
  Available: 'info',
  Running: 'success',
  Stopped: 'info',
  Initializing: 'attention',
  Warning: 'attention',
  Error: 'error',
  'Not Implemented': 'info',
  Unsupported: 'info',
};

const SECONDS_PER_DAY = 86_400;

interface GeneralInformationProps {
  readonly info: SystemInfo;
  readonly state: StateInfo;
  readonly uptimeSeconds: number;
  readonly stale: boolean;
}

/** The five real values of the general information block. Every value comes from the API. */
export function GeneralInformation({ info, state, uptimeSeconds, stale }: GeneralInformationProps) {
  const i18n = useI18n();
  const { t } = i18n;

  const days = Math.floor(uptimeSeconds / SECONDS_PER_DAY);
  const rest = uptimeSeconds % SECONDS_PER_DAY;
  const clock = [Math.floor(rest / 3600), Math.floor((rest % 3600) / 60), rest % 60]
    .map((part) => String(part).padStart(2, '0'))
    .join(':');
  const uptime = days > 0 ? t('dashboard.uptimeWithDays', { days, time: clock }) : clock;

  // Name and version when the system has both; the name alone; never a made-up value.
  const os = info.os.name === null ? null : info.os.version === null ? info.os.name : `${info.os.name} ${info.os.version}`;

  return (
    <StatGrid>
      <StatTile label={t('dashboard.state')} tone={STATE_TONES[state.state]}>
        {state.state === 'Warning' || state.state === 'Error' ? (
          <StateBadge
            state={state.state}
            reason={state.reason === null ? t('dashboard.noReason') : presentStateReason(state.reason, i18n)}
          />
        ) : (
          <StateBadge state={state.state} />
        )}
        {stale && <StaleMark />}
      </StatTile>
      <StatTile label={t('dashboard.uptime')} tone="info">
        <Value value={uptime} stale={stale} />
      </StatTile>
      <StatTile label={t('dashboard.os')} tone="identity" compact>
        <Value value={os} />
      </StatTile>
      <StatTile label={t('dashboard.hardwareModel')} tone="attention" compact>
        <Value value={info.hardwareModel} />
      </StatTile>
      <StatTile label={t('dashboard.version')} tone="success">
        <Value value={`${info.version}.${String(info.build.number)}`} />
      </StatTile>
    </StatGrid>
  );
}
