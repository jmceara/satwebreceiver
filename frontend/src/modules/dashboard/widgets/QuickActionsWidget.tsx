// SPDX-License-Identifier: GPL-3.0-or-later

import type { LucideIcon } from 'lucide-react';
import { useCallback } from 'react';
import { Link } from 'react-router';

import { useRequest } from '../../../api/useRequest';
import { Icon } from '../../../components/Icon';
import { AntennaIcon, FlowIcon, GridIcon, ReceiverIcon } from '../../../components/stationIcons';
import { useI18n } from '../../../i18n/useI18n';
import type { ModuleId } from '../../../shared/interfaceMode/registry';
import { usePipelines } from '../../pipeline-manager/usePipelines';
import { useModulePath } from './moduleLinks';
import { useWidgetServices } from './services';

interface Action {
  readonly module: ModuleId;
  readonly icon: LucideIcon;
  readonly accent: 'info' | 'success';
  readonly title: string;
  readonly detail: string;
}

/** The first receiver by its model and whether the computer sees it; a count when there are more. */
function useReceiverText(enabled: boolean): string {
  const { t } = useI18n();
  const { content } = useWidgetServices();
  const { api } = content;
  const load = useCallback((signal: AbortSignal) => (enabled ? api.getSdrDevices({ signal }) : Promise.resolve(null)), [api, enabled]);
  const request = useRequest(load);
  if (request.data === null) return t('quickActions.receiversText');
  const devices = request.data.devices;
  const first = devices.find((device) => device.detected) ?? devices[0];
  if (first === undefined) return t('quickActions.noReceiver');
  const text = t(first.detected ? 'quickActions.receiverConnected' : 'quickActions.receiverMissing', { name: first.model ?? first.id });
  return devices.length > 1 ? t('quickActions.receiverMore', { first: text, count: devices.length - 1 }) : text;
}

/**
 * The four places an operator goes to most (look of the approved mockup): real links, each with a real line of state under it. A
 * page the person has no permission for is left out.
 */
export default function QuickActionsWidget() {
  const { t } = useI18n();
  const pathOf = useModulePath();
  const { processing } = useWidgetServices();
  const pipelines = usePipelines(processing.pipelines);
  const receivers = useReceiverText(pathOf('sdr-manager') !== null);
  const instance = pipelines.status === 'ready' ? (pipelines.list.instances.find((entry) => entry.state.name === 'Running') ?? pipelines.list.instances[0]) : undefined;
  const pipelineText =
    pipelines.status !== 'ready'
      ? t('quickActions.pipelinesText')
      : instance === undefined
        ? t('quickActions.noPipeline')
        : t(instance.state.name === 'Running' ? 'quickActions.pipelineRunning' : instance.state.name === 'Stopped' ? 'quickActions.pipelineStopped' : 'quickActions.pipelineOther', { name: instance.name });
  const actions: readonly Action[] = [
    { module: 'image-gallery', icon: GridIcon, accent: 'info', title: t('quickActions.gallery'), detail: t('quickActions.galleryText') },
    { module: 'sdr-manager', icon: ReceiverIcon, accent: 'success', title: t('quickActions.receivers'), detail: receivers },
    { module: 'pipeline-manager', icon: FlowIcon, accent: 'success', title: t('quickActions.pipelines'), detail: pipelineText },
    { module: 'antenna-alignment', icon: AntennaIcon, accent: 'success', title: t('quickActions.antenna'), detail: t('quickActions.antennaText') },
  ];
  const offered = actions.flatMap((action) => {
    const path = pathOf(action.module);
    return path === null ? [] : [{ ...action, path }];
  });
  if (offered.length === 0) return <p className="muted">{t('quickActions.none')}</p>;
  return (
    <ul className="quick-actions">
      {offered.map((action) => (
        <li key={action.module}>
          <Link to={action.path}>
            <span className={`nav-icon accent-${action.accent}`}>
              <Icon icon={action.icon} />
            </span>
            <span>
              <b>{action.title}</b>
              <small>{action.detail}</small>
            </span>
          </Link>
        </li>
      ))}
    </ul>
  );
}
