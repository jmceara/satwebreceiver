// SPDX-License-Identifier: GPL-3.0-or-later

import { ResourcesBlock } from '../ResourcesBlock';
import { useWidgetServices } from './services';

/** Processor, memory, temperature and storage of the computer: the resources block of the dashboard of before ADR-044. */
export default function ComputerHealthWidget() {
  return <ResourcesBlock services={useWidgetServices().monitor} />;
}
