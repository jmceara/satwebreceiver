// SPDX-License-Identifier: GPL-3.0-or-later

import { LogOut } from 'lucide-react';

import type { ApiClient } from '../../api/client';
import type { SessionSummary } from '../../api/types';
import { Can } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';

export type SessionsApi = Pick<ApiClient, 'getSessions' | 'revokeSession' | 'revokeOtherSessions'>;

interface UserSessionsProps {
  readonly name: string;
  /** The live sessions of this user. */
  readonly sessions: readonly SessionSummary[];
  readonly busy: boolean;
  /** Asks to end one session (the screen confirms first). */
  readonly onRevoke: (session: SessionSummary) => void;
}

/**
 * The live sessions of one user (task 173; the *Sessions* section of the user since task 333): from
 * which device and address, when they signed in and last used it, and when it ends. An administrator
 * ends one session, never their own here; the person whose session ended sees the sign-in screen on
 * their next request. A token is never shown: the server does not send one.
 */
export function UserSessions({ name, sessions, busy, onRevoke }: UserSessionsProps) {
  const { t, formatDateTime } = useI18n();
  const time = (value: string) => formatDateTime(new Date(value), 'utc');

  if (sessions.length === 0) return <p className="admin-muted">{t('administration.sessions.userEmpty', { name })}</p>;
  return (
    <div className="playback-scroll">
      <table className="playback-table">
        <caption className="visually-hidden">{t('administration.sessions.captionOf', { name })}</caption>
        <thead>
          <tr>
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
              <th scope="row" className="admin-device">
                {session.userAgent === '' ? t('administration.sessions.unknownDevice') : session.userAgent}
                {session.current && <Badge dot={false}>{t('administration.sessions.current')}</Badge>}
              </th>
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
                      onRevoke(session);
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
  );
}
