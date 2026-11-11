// SPDX-License-Identifier: GPL-3.0-or-later

import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { StateBadge } from '../../components/StateBadge';

interface NotImplementedBlockProps {
  /** Already translated block title. */
  readonly title: string;
  /** One sentence: what is not available. No fields, dashes, empty meters or sample values. */
  readonly text: string;
}

/** A block of the dashboard whose data does not exist yet: title, the state and one sentence. */
export function NotImplementedBlock({ title, text }: NotImplementedBlockProps) {
  return (
    <Card>
      <CardHeader title={title} />
      <CardBody>
        <div className="dashboard-block">
          <StateBadge state="Not Implemented" />
          <p>{text}</p>
        </div>
      </CardBody>
    </Card>
  );
}
