// SPDX-License-Identifier: GPL-3.0-or-later

import { ChartLine, LogOut, Menu, Pause, Pencil, Plus, Search, Settings, SlidersHorizontal, Sun, Clock, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { api } from '../../api';
import { presentApiError } from '../../api/present';
import { useRequest } from '../../api/useRequest';
import { usePermissions } from '../../app/permissions';
import { useOptionalSession } from '../../app/session';
import { Icon } from '../../components/Icon';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import type { TranslationKey } from '../../i18n/catalog';
import { FIGURE_GROUPS, useFigures } from '../../modules/dashboard/widgets/figures';
import { sectionShown, UNLISTED_SECTIONS } from '../../shared/interfaceMode/registry';
import { MENU_VARIANTS, useOptionalPreferencesService } from '../../shared/preferences';
import { sendPageCommand, type PageCommand } from '../../shared/pageCommands';
import { useThemeSwitch } from '../useThemeSwitch';
import { MenuDialog } from './MenuDialog';
import { useMenu } from './menuContext';
import type { MenuItem } from './variants';

const RANGES = [
  ['15m', 'charts.range.m15'],
  ['1h', 'charts.range.h1'],
  ['6h', 'charts.range.h6'],
  ['24h', 'charts.range.h24'],
  ['7d', 'charts.range.d7'],
] as const;

/** The sections of Configuration that have an address: `/configuration?section=<name>`. */
const SECTIONS = ['general', 'network', 'interface', 'security', 'reception', 'sdr', 'satellites', 'antenna', 'processing', 'storage', 'database', 'images', 'monitoring', 'plugins'] as const;

interface Entry {
  readonly id: string;
  readonly title: string;
  readonly note: string;
  readonly icon: LucideIcon;
  readonly accent: string;
  readonly advanced: boolean;
  /** What the search reads besides the title. */
  readonly words: string;
  readonly run: () => void;
}

/** Lower case and without accents, so that "recepcao" finds "Recepção". */
function plain(text: string): string {
  return text.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase();
}

function matches(entry: Entry, query: string): boolean {
  const text = plain(`${entry.title} ${entry.words}`);
  return query.split(/\s+/).every((word) => text.includes(word));
}

/**
 * *Search everything* (Ctrl+K): pages, sections of the Configuration, real actions and measurements. Nothing in it changes the
 * reception.
 */
export default function CommandPalette() {
  const i18n = useI18n();
  const { t } = i18n;
  const menu = useMenu();
  const { items, recent, mode, close } = menu;
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const granted = usePermissions();
  const session = useOptionalSession();
  const preferences = useOptionalPreferencesService();
  const theme = useThemeSwitch();
  const toasts = useToast();
  const listId = useId();
  const [text, setText] = useState('');
  const [selected, setSelected] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  // The dashboard, which the measurements and some actions open, exists in the Advanced mode only (ADR-046).
  const home = mode === 'advanced' && granted.has('dashboard.view');
  const canMeasure = home && granted.has('monitor.view');
  const load = useCallback((signal: AbortSignal) => (canMeasure ? api.getMonitorSnapshot({ signal }) : Promise.resolve(null)), [canMeasure]);
  const snapshot = useRequest(load);
  const figures = useFigures(snapshot.data?.measurements ?? null, undefined, null);
  const query = plain(text.trim());

  const groups = useMemo(() => {
    const go = (path: string) => () => {
      if (path === pathname) close();
      // The entry of the palette in the history becomes the page.
      else void navigate(path, { replace: true });
    };
    const onDashboard = (command: PageCommand) => () => {
      sendPageCommand(command);
      go('/')();
    };
    const page = (item: MenuItem): Entry => {
      const title = t(item.labelKey);
      const former = t(item.module.labelKey);
      const byFormer = query !== '' && former !== title && !plain(title).includes(query) && plain(former).includes(query);
      return {
        id: `page-${item.id}`,
        title,
        note: byFormer ? t('menu.palette.pageName', { name: former }) : item.group === null ? '' : t(item.group.labelKey),
        icon: item.icon,
        accent: item.accent,
        advanced: item.advanced,
        words: `${former} ${item.group === null ? '' : t(item.group.labelKey)}`,
        run: go(item.path),
      };
    };
    const action = (id: string, title: string, icon: LucideIcon, run: () => void, words = ''): Entry => ({ id: `action-${id}`, title, note: '', icon, accent: 'muted', advanced: false, words, run });
    const then = (run: () => void) => () => {
      close();
      run();
    };
    const actions: Entry[] = [
      ...(home
        ? [
            action('edit', t('menu.palette.edit'), Pencil, onDashboard({ kind: 'edit' })),
            action('picker', t('menu.palette.picker'), Plus, onDashboard({ kind: 'picker' })),
            ...(pathname === '/' ? [action('pause', t('menu.palette.pause'), Pause, onDashboard({ kind: 'pause' }))] : []),
          ]
        : []),
      action('theme', theme.label, Sun, then(theme.toggle)),
      action('mode', t(mode === 'simple' ? 'menu.palette.advanced' : 'menu.palette.simple'), Settings, then(() => {
        menu.changeMode(mode === 'simple' ? 'advanced' : 'simple');
      })),
      ...(home ? RANGES.map(([range, key]) => action(`range-${range}`, t('menu.palette.range', { range: t(key) }), Clock, onDashboard({ kind: 'range', range }))) : []),
      ...(preferences === null
        ? []
        : MENU_VARIANTS.filter((variant) => variant !== menu.variant.id).map((variant) =>
            action(`menu-${variant}`, t('menu.palette.menu', { name: t(`preferences.menuVariant.value.${variant}`) }), Menu, then(() => {
              preferences.update({ menuVariant: variant });
            })),
          )),
      ...(session?.user == null
        ? []
        : [
            action('sign-out', t('session.account.signOut'), LogOut, then(() => {
              session.signOut().catch((error: unknown) => {
                toasts.notify({ role: 'error', message: t('session.account.signOutFailed', { reason: presentApiError(error, i18n).message }) });
              });
            })),
          ]),
    ];
    const pages = items.map(page);
    if (query === '') {
      return [
        { title: t('menu.groups.recent'), entries: recent.slice(0, 3).map((item) => ({ ...page(item), id: `recent-${item.id}` })) },
        { title: t('menu.palette.pages'), entries: pages.filter((entry) => !entry.advanced).slice(0, 6) },
        { title: t('menu.palette.actions'), entries: actions.slice(0, 4) },
      ];
    }
    const settings = items.find((item) => item.id === 'configuration');
    const sections: Entry[] =
      settings === undefined
        ? []
        : SECTIONS.filter((section) => !UNLISTED_SECTIONS.includes(section)).map((section) => ({
            id: `section-${section}`,
            title: t(`configuration.section.${section}` as TranslationKey),
            note: t(settings.labelKey),
            icon: SlidersHorizontal,
            accent: 'muted',
            advanced: !sectionShown('simple', section),
            words: `${t(settings.labelKey)} ${t('modules.configuration')}`,
            run: go(`/configuration?section=${section}`),
          }));
    const measured: Entry[] = FIGURE_GROUPS.flatMap((group) =>
      (figures.get(group) ?? []).map((figure) => ({
        id: `metric-${figure.name}`,
        title: figure.label,
        note: figure.value,
        icon: ChartLine,
        accent: 'muted',
        advanced: false,
        words: `${figure.name} ${t(`allMetrics.group.${group}`)}`,
        run: onDashboard({ kind: 'metric', search: figure.label }),
      })),
    );
    const first = (entry: Entry) => (plain(entry.title).startsWith(query) ? 0 : 1);
    const found = (entries: readonly Entry[], most: number) => entries.filter((entry) => matches(entry, query)).sort((a, b) => first(a) - first(b)).slice(0, most);
    return [
      { title: t('menu.palette.pages'), entries: found([...pages, ...sections], 7) },
      { title: t('menu.palette.actions'), entries: found(actions, 5) },
      { title: t('menu.palette.metrics'), entries: found(measured, 7) },
    ];
  }, [query, items, recent, figures, home, i18n, t, menu, mode, close, navigate, pathname, preferences, session, theme, toasts]);

  const flat = groups.flatMap((group) => group.entries);
  const at = Math.min(selected, Math.max(0, flat.length - 1));
  const optionId = (index: number) => `${listId}-${String(index)}`;
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [at, query]);

  let index = -1;
  return (
    <MenuDialog label={t('menu.search')} className="menu-palette" onClose={close}>
      <label className="menu-palette-find">
        <Icon icon={Search} />
        <input
          type="text"
          role="combobox"
          aria-expanded="true"
          aria-controls={listId}
          aria-label={t('menu.palette.placeholder')}
          aria-activedescendant={flat.length === 0 ? undefined : optionId(at)}
          placeholder={t('menu.palette.placeholder')}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          data-autofocus
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setSelected(0);
          }}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
              event.preventDefault();
              if (flat.length > 0) setSelected((at + (event.key === 'ArrowDown' ? 1 : -1) + flat.length) % flat.length);
            } else if (event.key === 'Enter') {
              event.preventDefault();
              flat[at]?.run();
            }
          }}
        />
        <kbd>{t('menu.palette.escape')}</kbd>
      </label>
      <div id={listId} className="menu-palette-list" role="listbox" aria-label={t('menu.palette.results')} ref={list}>
        {groups
          .filter((group) => group.entries.length > 0)
          .map((group) => (
            <div key={group.title} role="group" aria-label={group.title}>
              <h3 role="presentation">{group.title}</h3>
              {group.entries.map((entry) => {
                index += 1;
                const mine = index;
                return (
                  <div key={entry.id} id={optionId(mine)} className="menu-palette-row" role="option" aria-selected={mine === at} onClick={entry.run}>
                    <span className={`nav-icon accent-${entry.accent}`}>
                      <Icon icon={entry.icon} />
                    </span>
                    <span className="menu-palette-title">{entry.title}</span>
                    <small>{entry.note}</small>
                    {entry.advanced && <b className="menu-tag">{t('menu.advanced')}</b>}
                  </div>
                );
              })}
            </div>
          ))}
      </div>
      {flat.length === 0 && (
        <p className="menu-palette-none" role="status">
          {t('menu.palette.nothing')}
        </p>
      )}
    </MenuDialog>
  );
}
