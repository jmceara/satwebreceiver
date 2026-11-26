// SPDX-License-Identifier: GPL-3.0-or-later

import { MonitorX } from 'lucide-react';
import { useCallback, useRef, useState } from 'react';
import { useNavigate } from 'react-router';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { SessionSummary, UserRole, UserSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can, useCan } from '../../app/permissions';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { CANCELLED, refused, SAVED, type ItemSaveResult } from '../configuration/itemSave';
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type ItemAction,
  type ItemSection,
  type ScreenDescription,
} from '../../shared/collection';
import { CreateUserDialog, ResetPasswordDialog, ROLE_HELP_KEYS, ROLE_KEYS } from './UserDialogs';
import { UserSessions, type SessionsApi } from './UserSessions';

export type UsersApi = Pick<
  ApiClient,
  'getUsers' | 'createUser' | 'setUserRole' | 'setUserEnabled' | 'resetUserPassword' | 'deleteUser' | 'revokeUserSessions'
>;

const MODULE = 'administration';

type Confirming =
  | { readonly kind: 'delete'; readonly user: UserSummary }
  | { readonly kind: 'disable'; readonly user: UserSummary }
  | { readonly kind: 'revoke'; readonly user: UserSummary }
  | { readonly kind: 'role'; readonly user: UserSummary; readonly role: UserRole }
  | { readonly kind: 'session'; readonly session: SessionSummary }
  | { readonly kind: 'others'; readonly count: number };

/** The item id of a user in the route (`/administration/<name>/<section>`): the name, unique and safe in an address. */
export function userItemId(user: UserSummary): string {
  return user.name;
}

/**
 * The users of the station (task 173), a collection screen since task 333 (ADR-038): each user is an
 * item with the sections *Overview*, *Role* and *Sessions*. Add (a dialog), change the role (saved from
 * the *Role* section after a confirmation), disable or enable, reset the password (a dialog: the user
 * must choose a new one), end the sessions (all of a user, one, or every other one) and delete. Every
 * change that ends sessions or removes a user asks first. The server refuses to leave no enabled
 * administrator, and its answer is shown. Only `users.manage` sees the changes; the server decides.
 */
export function UsersScreen({ api, currentName }: { readonly api: UsersApi & SessionsApi; readonly currentName: string | null }) {
  const i18n = useI18n();
  const { t, formatDateTime, formatNumber } = i18n;
  const toasts = useToast();
  const navigate = useNavigate();
  const mayManage = useCan('users.manage');
  const loadUsers = useCallback((signal: AbortSignal) => api.getUsers({ signal }), [api]);
  const list = useRequest(loadUsers);
  const loadSessions = useCallback((signal: AbortSignal) => api.getSessions({ signal }), [api]);
  const sessionList = useRequest(loadSessions);
  const [creating, setCreating] = useState(false);
  const [resetting, setResetting] = useState<UserSummary | null>(null);
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [busy, setBusy] = useState(false);
  // The save of the Role section waits for the confirmation of the change.
  const roleAnswer = useRef<((result: ItemSaveResult) => void) | null>(null);

  const reload = () => {
    list.reload();
    sessionList.reload();
  };

  async function perform(action: () => Promise<unknown>, success: string): Promise<boolean> {
    setBusy(true);
    try {
      await action();
      toasts.notify({ role: 'success', message: success });
      return true;
    } catch (error) {
      toasts.notify({ role: 'error', message: presentApiError(error, i18n).message });
      return false;
    } finally {
      setBusy(false);
      reload();
    }
  }

  if (list.data === null) {
    return (
      <>
        <PageHeader title={t('modules.administration')} subtitle={t('administration.intro')} />
        {list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />}
      </>
    );
  }
  const { users, roles } = list.data;
  const sessions = sessionList.data?.sessions ?? null;
  const others = sessions === null ? 0 : sessions.filter((session) => !session.current).length;
  const time = (value: string | null) => (value === null ? t('administration.users.never') : formatDateTime(new Date(value), 'utc'));
  const enabledWord = (user: UserSummary) => (user.enabled ? t('administration.users.enabled') : t('administration.users.disabled'));

  async function changeRole(user: UserSummary, role: UserRole): Promise<ItemSaveResult> {
    setBusy(true);
    try {
      await api.setUserRole(user.id, role);
      toasts.notify({ role: 'success', message: t('administration.users.roleDone', { name: user.name, role: t(ROLE_KEYS[role]) }) });
      return SAVED;
    } catch (error) {
      return refused(presentApiError(error, i18n).message);
    } finally {
      setBusy(false);
      reload();
    }
  }

  function confirmed(choice: Confirming) {
    setConfirming(null);
    switch (choice.kind) {
      case 'delete': {
        const { user } = choice;
        void perform(() => api.deleteUser(user.id), t('administration.users.deleted', { name: user.name })).then((done) => {
          if (done) void navigate(collectionPath(MODULE));
        });
        break;
      }
      case 'disable':
        void perform(() => api.setUserEnabled(choice.user.id, false), t('administration.users.disabledDone', { name: choice.user.name }));
        break;
      case 'revoke':
        void perform(() => api.revokeUserSessions(choice.user.id), t('administration.users.revokedDone', { name: choice.user.name }));
        break;
      case 'role': {
        const answer = roleAnswer.current;
        roleAnswer.current = null;
        void changeRole(choice.user, choice.role).then((result) => answer?.(result));
        break;
      }
      case 'session':
        void perform(() => api.revokeSession(choice.session.id), t('administration.sessions.revokedOne', { name: choice.session.userName }));
        break;
      case 'others':
        void perform(() => api.revokeOtherSessions(), t('administration.sessions.revokedOthers'));
        break;
    }
  }

  function cancelled() {
    if (confirming?.kind === 'role') {
      roleAnswer.current?.(CANCELLED);
      roleAnswer.current = null;
    }
    setConfirming(null);
  }

  const confirmText = (choice: Confirming) => {
    switch (choice.kind) {
      case 'delete': {
        const name = choice.user.name;
        return { title: t('administration.users.deleteTitle', { name }), message: t('administration.users.deleteText', { name }), confirm: t('common.delete') };
      }
      case 'disable': {
        const name = choice.user.name;
        return { title: t('administration.users.disableTitle', { name }), message: t('administration.users.disableText', { name }), confirm: t('administration.users.disable') };
      }
      case 'revoke': {
        const name = choice.user.name;
        return { title: t('administration.users.revokeTitle', { name }), message: t('administration.users.revokeText', { name }), confirm: t('administration.users.revokeConfirm') };
      }
      case 'role': {
        const name = choice.user.name;
        return {
          title: t('administration.users.roleTitle', { name }),
          message: t('administration.users.roleText', { name, role: t(ROLE_KEYS[choice.role]) }),
          confirm: t('common.confirm'),
        };
      }
      case 'session':
        return {
          title: t('administration.sessions.revokeTitle'),
          message: t('administration.sessions.revokeText', { name: choice.session.userName, address: choice.session.clientAddress }),
          confirm: t('administration.sessions.revokeConfirm'),
        };
      case 'others':
        return {
          title: t('administration.sessions.revokeOthersTitle'),
          message: t('administration.sessions.revokeOthersText', { count: choice.count }),
          confirm: t('administration.sessions.revokeConfirm'),
        };
    }
  };
  const shown = confirming === null ? null : confirmText(confirming);

  function actionsOf(user: UserSummary): ItemAction[] {
    if (!mayManage) return [];
    const name = user.name;
    return [
      user.enabled
        ? {
            id: 'disable',
            label: t('administration.users.disable'),
            disabled: busy,
            onAct: () => {
              setConfirming({ kind: 'disable', user });
            },
          }
        : {
            id: 'enable',
            label: t('administration.users.enable'),
            disabled: busy,
            onAct: () => {
              void perform(() => api.setUserEnabled(user.id, true), t('administration.users.enabledDone', { name }));
            },
          },
      {
        id: 'reset',
        label: t('administration.users.reset'),
        disabled: busy,
        onAct: () => {
          setResetting(user);
        },
      },
      {
        id: 'revoke',
        label: t('administration.users.revoke'),
        disabled: busy || user.sessions === 0,
        onAct: () => {
          setConfirming({ kind: 'revoke', user });
        },
      },
      {
        id: 'delete',
        label: t('common.delete'),
        danger: true,
        disabled: busy,
        onAct: () => {
          setConfirming({ kind: 'delete', user });
        },
      },
    ];
  }

  function sectionsOf(user: UserSummary): ItemSection[] {
    const own = sessions === null ? null : sessions.filter((session) => session.userId === user.id);
    const overview: ItemSection = {
      id: 'overview',
      label: t('administration.section.overview'),
      blocks: [
        {
          kind: 'facts',
          rows: [
            { id: 'role', label: t('administration.users.role'), value: t(ROLE_KEYS[user.role]) },
            { id: 'allows', label: t('administration.users.allows'), value: t(ROLE_HELP_KEYS[user.role]) },
            { id: 'state', label: t('administration.users.status'), value: enabledWord(user) },
            {
              id: 'password',
              label: t('administration.users.password'),
              value: user.mustChangePassword ? t('administration.users.mustChangeBadge') : t('administration.users.passwordChosen'),
            },
            { id: 'created', label: t('administration.users.createdAt'), value: time(user.createdAt) },
            { id: 'lastSignIn', label: t('administration.users.lastSignIn'), value: time(user.lastSignInAt) },
            { id: 'sessions', label: t('administration.users.sessions'), value: formatNumber(user.sessions), mono: true },
          ],
        },
      ],
    };
    const role: ItemSection = {
      id: 'role',
      label: t('administration.section.role'),
      blocks: [
        { kind: 'text', text: t('administration.users.subtitle') },
        mayManage
          ? {
              kind: 'settings',
              groups: [
                {
                  id: 'role',
                  label: t('administration.users.role'),
                  fields: [
                    {
                      key: 'administration.users.role',
                      option: 'role',
                      label: t('administration.users.roleOf', { name: user.name }),
                      help: t('administration.users.roleFieldHelp'),
                      control: { type: 'choice', choices: roles.map((value) => ({ value, label: t(ROLE_KEYS[value]) })) },
                      value: user.role,
                      mode: 'simple',
                    },
                  ],
                },
              ],
              save: (changes) => {
                const chosen = roles.find((candidate) => candidate === changes.role);
                if (chosen === undefined || chosen === user.role) return Promise.resolve(SAVED);
                return new Promise<ItemSaveResult>((resolve) => {
                  roleAnswer.current = resolve;
                  setConfirming({ kind: 'role', user, role: chosen });
                });
              },
            }
          : {
              kind: 'facts',
              rows: [
                { id: 'role', label: t('administration.users.role'), value: t(ROLE_KEYS[user.role]) },
                { id: 'allows', label: t('administration.users.allows'), value: t(ROLE_HELP_KEYS[user.role]) },
              ],
            },
      ],
    };
    const sessionSection: ItemSection = {
      id: 'sessions',
      label: t('administration.section.sessions'),
      blocks: [
        {
          kind: 'live',
          summary: own === null ? undefined : t('administration.sessions.count', { count: own.length }),
          content:
            own === null ? (
              sessionList.status === 'error' ? (
                <ErrorBlock error={sessionList.error} onRetry={sessionList.reload} />
              ) : (
                <LoadingIndicator />
              )
            ) : (
              <UserSessions
                name={user.name}
                sessions={own}
                busy={busy}
                onRevoke={(session) => {
                  setConfirming({ kind: 'session', session });
                }}
              />
            ),
        },
      ],
    };
    return [overview, role, sessionSection];
  }

  function itemOf(user: UserSummary): CollectionItem {
    const you = currentName !== null && user.name.toLowerCase() === currentName.toLowerCase();
    return {
      id: userItemId(user),
      name: user.name,
      description: t(ROLE_HELP_KEYS[user.role]),
      state: user.enabled ? { name: 'Available' } : { name: 'Stopped', reason: t('administration.users.disabled') },
      tag: you ? t('administration.users.you') : undefined,
      summary: {
        role: t(ROLE_KEYS[user.role]),
        lastSignIn: time(user.lastSignInAt),
        sessions: formatNumber(user.sessions),
      },
      actions: actionsOf(user),
      alert: user.mustChangePassword
        ? { tone: 'info', title: t('administration.users.mustChangeBadge'), text: t('administration.users.mustChangeText', { name: user.name }) }
        : undefined,
      sections: sectionsOf(user),
    };
  }

  const toolbar = (
    <Can permission="users.manage">
      <div className="admin-actions">
        <Button
          disabled={busy || others === 0}
          onClick={() => {
            setConfirming({ kind: 'others', count: others });
          }}
        >
          <Icon icon={MonitorX} />
          {t('administration.sessions.revokeOthers')}
        </Button>
      </div>
    </Can>
  );

  const description: ScreenDescription = {
    module: MODULE,
    title: t('modules.administration'),
    purpose: t('administration.intro'),
    noun: { one: t('administration.noun.one'), many: t('administration.noun.many') },
    add: mayManage
      ? {
          label: t('administration.users.add'),
          onAdd: () => {
            setCreating(true);
          },
        }
      : undefined,
    summaryColumns: [
      { id: 'role', label: t('administration.users.role') },
      { id: 'lastSignIn', label: t('administration.users.lastSignIn') },
      { id: 'sessions', label: t('administration.users.sessions') },
    ],
    items: users.map(itemOf),
    empty: { title: t('administration.users.emptyTitle'), text: t('administration.users.emptyText') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} />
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
          reload();
          void navigate(collectionPath(MODULE, request.userName));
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
          reload();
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
          if (confirming !== null) confirmed(confirming);
        }}
        onCancel={cancelled}
      />
    </>
  );
}
