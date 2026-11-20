// SPDX-License-Identifier: GPL-3.0-or-later

import { KeyRound, LogOut, Trash2, UserPlus, UserX, UserCheck } from 'lucide-react';
import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { UserRole, UserSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { CreateUserDialog, ResetPasswordDialog, ROLE_KEYS } from './UserDialogs';

export type UsersApi = Pick<
  ApiClient,
  'getUsers' | 'createUser' | 'setUserRole' | 'setUserEnabled' | 'resetUserPassword' | 'deleteUser' | 'revokeUserSessions'
>;

type Confirming =
  | { readonly kind: 'delete'; readonly user: UserSummary }
  | { readonly kind: 'disable'; readonly user: UserSummary }
  | { readonly kind: 'revoke'; readonly user: UserSummary }
  | { readonly kind: 'role'; readonly user: UserSummary; readonly role: UserRole };

/**
 * The users of the station (task 173): create, change the role, disable or enable, reset the
 * password (the user must choose a new one), end the sessions and delete. Every change that ends
 * sessions or removes a user asks first. The server refuses to leave no enabled administrator, and
 * its answer is shown.
 */
export function UsersPanel({ api, currentName }: { readonly api: UsersApi; readonly currentName: string | null }) {
  const i18n = useI18n();
  const { t, formatDateTime } = i18n;
  const toasts = useToast();
  const load = useCallback((signal: AbortSignal) => api.getUsers({ signal }), [api]);
  const list = useRequest(load);
  const [creating, setCreating] = useState(false);
  const [resetting, setResetting] = useState<UserSummary | null>(null);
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
  const { users, roles } = list.data;

  function confirmedAction(choice: Confirming) {
    setConfirming(null);
    const { user } = choice;
    switch (choice.kind) {
      case 'delete':
        void perform(() => api.deleteUser(user.id), t('administration.users.deleted', { name: user.name }));
        break;
      case 'disable':
        void perform(() => api.setUserEnabled(user.id, false), t('administration.users.disabledDone', { name: user.name }));
        break;
      case 'revoke':
        void perform(() => api.revokeUserSessions(user.id), t('administration.users.revokedDone', { name: user.name }));
        break;
      case 'role':
        void perform(
          () => api.setUserRole(user.id, choice.role),
          t('administration.users.roleDone', { name: user.name, role: t(ROLE_KEYS[choice.role]) }),
        );
        break;
    }
  }

  const confirmText = (choice: Confirming) => {
    const name = choice.user.name;
    switch (choice.kind) {
      case 'delete':
        return { title: t('administration.users.deleteTitle', { name }), message: t('administration.users.deleteText', { name }), confirm: t('common.delete') };
      case 'disable':
        return { title: t('administration.users.disableTitle', { name }), message: t('administration.users.disableText', { name }), confirm: t('administration.users.disable') };
      case 'revoke':
        return { title: t('administration.users.revokeTitle', { name }), message: t('administration.users.revokeText', { name }), confirm: t('administration.users.revokeConfirm') };
      case 'role':
        return {
          title: t('administration.users.roleTitle', { name }),
          message: t('administration.users.roleText', { name, role: t(ROLE_KEYS[choice.role]) }),
          confirm: t('common.confirm'),
        };
    }
  };
  const shown = confirming === null ? null : confirmText(confirming);

  return (
    <>
      <Card>
        <CardHeader
          title={t('administration.users.title')}
          subtitle={t('administration.users.subtitle')}
          actions={
            <Can permission="users.manage">
              <Button
                variant="primary"
                onClick={() => {
                  setCreating(true);
                }}
              >
                <Icon icon={UserPlus} />
                {t('administration.users.add')}
              </Button>
            </Can>
          }
        />
        <CardBody>
          <div className="playback-scroll">
            <table className="playback-table">
              <caption className="visually-hidden">{t('administration.users.caption')}</caption>
              <thead>
                <tr>
                  <th scope="col">{t('administration.users.name')}</th>
                  <th scope="col">{t('administration.users.role')}</th>
                  <th scope="col">{t('administration.users.status')}</th>
                  <th scope="col">{t('administration.users.lastSignIn')}</th>
                  <th scope="col">{t('administration.users.sessions')}</th>
                  <th scope="col">{t('administration.users.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {users.map((user) => (
                  <tr key={user.id}>
                    <th scope="row">
                      {user.name}
                      {currentName !== null && user.name.toLowerCase() === currentName.toLowerCase() && (
                        <Badge dot={false}>{t('administration.users.you')}</Badge>
                      )}
                    </th>
                    <td>
                      <Can permission="users.manage">
                        <Select
                          aria-label={t('administration.users.roleOf', { name: user.name })}
                          value={user.role}
                          disabled={busy}
                          onChange={(event) => {
                            const chosen = roles.find((candidate) => candidate === event.target.value);
                            if (chosen !== undefined && chosen !== user.role) setConfirming({ kind: 'role', user, role: chosen });
                          }}
                        >
                          {roles.map((role) => (
                            <option key={role} value={role}>
                              {t(ROLE_KEYS[role])}
                            </option>
                          ))}
                        </Select>
                      </Can>
                    </td>
                    <td>
                      <Badge tone={user.enabled ? 'success' : 'attention'}>
                        {user.enabled ? t('administration.users.enabled') : t('administration.users.disabled')}
                      </Badge>
                      {user.mustChangePassword && <Badge tone="info">{t('administration.users.mustChangeBadge')}</Badge>}
                    </td>
                    <td>
                      {user.lastSignInAt === null
                        ? t('administration.users.never')
                        : formatDateTime(new Date(user.lastSignInAt), 'utc')}
                    </td>
                    <td>{user.sessions}</td>
                    <td>
                      <Can permission="users.manage">
                        <div className="admin-row-actions">
                          {user.enabled ? (
                            <Button
                              disabled={busy}
                              aria-label={t('administration.users.disableUser', { name: user.name })}
                              onClick={() => {
                                setConfirming({ kind: 'disable', user });
                              }}
                            >
                              <Icon icon={UserX} />
                              {t('administration.users.disable')}
                            </Button>
                          ) : (
                            <Button
                              disabled={busy}
                              aria-label={t('administration.users.enableUser', { name: user.name })}
                              onClick={() => {
                                void perform(() => api.setUserEnabled(user.id, true), t('administration.users.enabledDone', { name: user.name }));
                              }}
                            >
                              <Icon icon={UserCheck} />
                              {t('administration.users.enable')}
                            </Button>
                          )}
                          <Button
                            disabled={busy}
                            aria-label={t('administration.users.resetUser', { name: user.name })}
                            onClick={() => {
                              setResetting(user);
                            }}
                          >
                            <Icon icon={KeyRound} />
                            {t('administration.users.reset')}
                          </Button>
                          <Button
                            disabled={busy || user.sessions === 0}
                            aria-label={t('administration.users.revokeUser', { name: user.name })}
                            onClick={() => {
                              setConfirming({ kind: 'revoke', user });
                            }}
                          >
                            <Icon icon={LogOut} />
                            {t('administration.users.revoke')}
                          </Button>
                          <Button
                            variant="danger"
                            disabled={busy}
                            aria-label={t('administration.users.deleteUser', { name: user.name })}
                            onClick={() => {
                              setConfirming({ kind: 'delete', user });
                            }}
                          >
                            <Icon icon={Trash2} />
                            {t('common.delete')}
                          </Button>
                        </div>
                      </Can>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </CardBody>
      </Card>
      <CreateUserDialog
        open={creating}
        roles={roles}
        onClose={() => {
          setCreating(false);
        }}
        onCreate={async (request) => {
          await api.createUser(request);
          setCreating(false);
          toasts.notify({ role: 'success', message: t('administration.users.created', { name: request.userName }) });
          list.reload();
        }}
      />
      <ResetPasswordDialog
        user={resetting}
        onClose={() => {
          setResetting(null);
        }}
        onReset={async (user, password) => {
          await api.resetUserPassword(user.id, password);
          setResetting(null);
          toasts.notify({ role: 'success', message: t('administration.users.resetDone', { name: user.name }) });
          list.reload();
        }}
      />
      <ConfirmDialog
        open={confirming !== null && shown !== null}
        title={shown?.title ?? ''}
        message={shown?.message ?? ''}
        confirmLabel={shown?.confirm ?? ''}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        tone={confirming?.kind === 'role' ? 'neutral' : 'danger'}
        onConfirm={() => {
          if (confirming !== null) confirmedAction(confirming);
        }}
        onCancel={() => {
          setConfirming(null);
        }}
      />
    </>
  );
}
