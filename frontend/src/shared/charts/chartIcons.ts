// SPDX-License-Identifier: GPL-3.0-or-later

import { createLucideIcon } from 'lucide-react';

/** The four ways to read a chart, drawn for the project in the style of the other icons (24 x 24, strokes only). */
export const ChartLineIcon = createLucideIcon('chart-view-line', [['path', { d: 'M3 17l5-7 5 4 8-9', key: 'line' }]]);
export const ChartAreaIcon = createLucideIcon('chart-view-area', [['path', { d: 'M3 20v-5l5-6 5 4 8-8v15z', key: 'area' }]]);
export const ChartBarsIcon = createLucideIcon('chart-view-bars', [['path', { d: 'M5 20v-7M10 20V8M15 20v-9M20 20V4', key: 'bars' }]]);
export const ChartTableIcon = createLucideIcon('chart-view-table', [['path', { d: 'M4 5h16v14H4zM4 10h16M4 14.5h16M10 5v14', key: 'table' }]]);
