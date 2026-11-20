// SPDX-License-Identifier: GPL-3.0-or-later

import { LogOut, MonitorX } from 'lucide-react';
import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { SessionSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';

export type SessionsApi = Pick<ApiClient, 'getSessions' | 'revokeSession' | 'revokeOtherSessions'>;

type Confirming = { readonly kind: 'one'; readonly session: SessionSummary } | { readonly kind: 'others' };

/**
 * The live sessions of the station (task 173): who is signed in, from which device and address, when
 * they signed in and last used it, and when it ends. An administrator ends one session or every
 * session but their own; the person whose session ended sees the sign-in screen on their next
 * request. A token is never shown: the server does not send one.
 */
export function SessionsPanel({ api }: { readonly api: SessionsApi }) {
  const i18n = useI18n();
  const { t, formatDateTime } = i18n;
  const toasts = useToast();
  const load = useCallback((signal: AbortSignal) => api.getSessions({ signal }), [api]);
  const list = useRequest(load);
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [busy, setBusy] = useState(false);

  async function perform(action: () => Promise<unknown>, success: string) {
    setBusy(true);
    try {
      await action();
      toasts.notify({ role: 'success', message: success });
    } catch (error) {
      toasts.notify({ role: 'error', message: presentApiError(error, i18n).message });
    } finally {
      setBusy(false);
      list.reload();
    }
  }

  if (list.data === null) {
    return list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />;
  }
  const { sessions } = list.data;
  const others = sessions.filter((session) => !session.current).length;
  const time = (value: string) => formatDateTime(new Date(value), 'utc');

  function confirmed(choice: Confirming) {
    setConfirming(null);
    if (choice.kind === 'one') {
      const { session } = choice;
      void perform(() => api.revokeSession(session.id), t('administration.sessions.revokedOne', { name: session.userName }));
    } else {
      void perform(() => api.revokeOtherSessions(), t('administration.sessions.revokedOthers'));
    }
  }

  return (
    <>
      <Card>
        <CardHeader
          title={t('administration.sessions.title')}
          subtitle={t('administration.sessions.subtitle')}
          actions={
            <Can permission="users.manage">
              <Button
                disabled={busy || others === 0}
                onClick={() => {
                  setConfirming({ kind: 'others' });
                }}
              >
                <Icon icon={MonitorX} />
                {t('administration.sessions.revokeOthers')}
              </Button>
            </Can>
          }
        />
        <CardBody>
          {sessions.length === 0 ? (
            <EmptyState icon={LogOut} title={t('administration.sessions.emptyTitle')}>
              {t('administration.sessions.emptyText')}
            </EmptyState>
          ) : (
            <div className="playback-scroll">
              <table className="playback-table">
                <caption className="visually-hidden">{t('administration.sessions.caption')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('administration.sessions.user')}</th>
                    <th scope="col">{t('administration.sessions.device')}</th>
                    <th scope="col">{t('administration.sessions.address')}</th>
                    <th scope="col">{t('administration.sessions.signedIn')}</th>
                    <th scope="col">{t('administration.sessions.lastUsed')}</th>
                    <th scope="col">{t('administration.sessions.expires')}</th>
                    <th scope="col">{t('administration.users.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {sessions.map((session) => (
                    <tr key={session.id}>
                      <th scope="row">
                        {session.userName}
                        {session.current && <Badge dot={false}>{t('administration.sessions.current')}</Badge>}
                      </th>
                      <td className="admin-device">{session.userAgent === '' ? t('administration.sessions.unknownDevice') : session.userAgent}</td>
                      <td>{session.clientAddress}</td>
                      <td>{time(session.createdAt)}</td>
                      <td>{time(session.lastUsedAt)}</td>
                      <td>{time(session.expiresAt)}</td>
                      <td>
                        <Can permission="users.manage">
                          <Button
                            disabled={busy || session.current}
                            title={session.current ? t('administration.sessions.currentHelp') : undefined}
                            aria-label={t('administration.sessions.revokeSession', { name: session.userName, address: session.clientAddress })}
                            onClick={() => {
                              setConfirming({ kind: 'one', session });
                            }}
                          >
                            <Icon icon={LogOut} />
                            {t('administration.sessions.revoke')}
                          </Button>
                        </Can>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </CardBody>
      </Card>
      <ConfirmDialog
        open={confirming !== null}
        title={confirming?.kind === 'one' ? t('administration.sessions.revokeTitle') : t('administration.sessions.revokeOthersTitle')}
        message={
          confirming?.kind === 'one'
            ? t('administration.sessions.revokeText', { name: confirming.session.userName, address: confirming.session.clientAddress })
            : t('administration.sessions.revokeOthersText', { count: others })
        }
        confirmLabel={t('administration.sessions.revokeConfirm')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onConfirm={() => {
          if (confirming !== null) confirmed(confirming);
        }}
        onCancel={() => {
          setConfirming(null);
        }}
      />
    </>
  );
}
