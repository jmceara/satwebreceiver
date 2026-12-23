// SPDX-License-Identifier: GPL-3.0-or-later

import { Button } from '../../components/Button';
import { useI18n } from '../../i18n/useI18n';

interface GroupToggleProps {
  /** Name of the group, in the accessible name of the control. */
  readonly groupName: string;
  /** How many choices the group lists. */
  readonly total: number;
  /** How many of them are chosen. */
  readonly chosen: number;
  /** `true` chooses every choice of the group, `false` clears it. */
  readonly onSet: (on: boolean) => void;
}

/**
 * Select all / Unselect all for one group of checkboxes (task 390). The label follows the state (every choice
 * chosen: Unselect all); the control is disabled for an empty group.
 */
export function GroupToggle({ groupName, total, chosen, onSet }: GroupToggleProps) {
  const { t } = useI18n();
  const all = total > 0 && chosen >= total;
  return (
    <Button
      type="button"
      variant="ghost"
      size="small"
      disabled={total === 0}
      aria-label={t(all ? 'groupToggle.unselectAllOf' : 'groupToggle.selectAllOf', { group: groupName })}
      onClick={() => {
        onSet(!all);
      }}
    >
      {t(all ? 'groupToggle.unselectAll' : 'groupToggle.selectAll')}
    </Button>
  );
}
