// SPDX-License-Identifier: GPL-3.0-or-later

import { Inbox, SearchX } from 'lucide-react';
import { useCallback, useState, type ComponentType } from 'react';
import { Link, useBlocker, useNavigate, useParams } from 'react-router';

import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { useLayoutStyle, type LayoutStyle } from '../layoutStyle';
import { LevelsShell } from './LevelsShell';
import { ListDetailShell, type ShellProps } from './ListDetailShell';
import { collectionPath, resolveRoute } from './route';
import { TablePanelShell } from './TablePanelShell';
import type { ScreenDescription } from './types';

export { collectionPath, resolveRoute };

/** The shell of each style delivered so far; a style absent here is drawn as *list-detail* until its task. */
const SHELLS: Partial<Record<LayoutStyle, ComponentType<ShellProps>>> = {
  'list-detail': ListDetailShell,
  'table-panel': TablePanelShell,
  levels: LevelsShell,
};

/**
 * The host of a collection screen (ADR-038): reads the description, the route and the resolved
 * layout style, and renders the shell of that style. *List-detail*, *table-panel* and *levels* exist so far;
 * any other style falls back to *list-detail* until its task. The style never changes the address. Leaving an
 * item or a section with unsaved settings asks first, for the links, the tabs, closing the side panel and
 * the browser's back button alike.
 */
export function CollectionScreen({ description }: { readonly description: ScreenDescription }) {
  const { t } = useI18n();
  const params = useParams<{ item?: string; section?: string }>();
  const navigate = useNavigate();
  const { style } = useLayoutStyle();
  const [dirty, setDirty] = useState(false);
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) => dirty && currentLocation.pathname !== nextLocation.pathname,
  );
  const onDirtyChange = useCallback((value: boolean) => {
    setDirty(value);
  }, []);

  const header = (
    <>
      <PageHeader title={description.title} subtitle={description.purpose} />
      {description.toolbar !== undefined && <div className="collection-toolbar">{description.toolbar}</div>}
    </>
  );
  if (description.items.length === 0) {
    return (
      <>
        {header}
        <div className="collection-surface">
          <EmptyState
            icon={Inbox}
            title={description.empty.title}
            action={
              description.add === undefined ? undefined : (
                <Button variant="secondary" onClick={description.add.onAdd}>
                  {description.add.label}
                </Button>
              )
            }
          >
            {description.empty.text}
          </EmptyState>
        </div>
      </>
    );
  }

  const { item, section } = resolveRoute(description, params.item, params.section);
  const notFound = (
    <EmptyState
      icon={SearchX}
      title={
        item === null
          ? t('collection.notFoundItem', { noun: description.noun.one, id: params.item ?? '' })
          : t('collection.notFoundSection', { noun: description.noun.one, id: params.section ?? '' })
      }
      action={<Link to={collectionPath(description.module)}>{t('collection.backToList', { noun: description.noun.many })}</Link>}
    />
  );
  const Shell = SHELLS[style] ?? ListDetailShell;

  return (
    <>
      {header}
      <Shell
        description={description}
        item={item}
        section={section}
        itemNamed={params.item !== undefined}
        sectionNamed={params.section !== undefined}
        notFound={notFound}
        onOpenItem={(id) => {
          void navigate(collectionPath(description.module, id));
        }}
        onOpenSection={(id) => {
          if (item !== null) void navigate(collectionPath(description.module, item.id, id));
        }}
        onCloseItem={() => {
          void navigate(collectionPath(description.module));
        }}
        onDirtyChange={onDirtyChange}
      />
      <ConfirmDialog
        open={blocker.state === 'blocked'}
        tone="neutral"
        title={t('collection.leaveTitle')}
        message={t('collection.leaveText')}
        confirmLabel={t('collection.leaveConfirm')}
        cancelLabel={t('collection.leaveCancel')}
        closeLabel={t('common.close')}
        onConfirm={() => {
          setDirty(false);
          blocker.proceed?.();
        }}
        onCancel={() => {
          blocker.reset?.();
        }}
      />
    </>
  );
}
