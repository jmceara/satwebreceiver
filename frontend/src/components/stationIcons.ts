// SPDX-License-Identifier: GPL-3.0-or-later

import { createLucideIcon } from 'lucide-react';

/**
 * The icons of the approved mockup of style D (docs/frontend/mockups/dashboard-mockup-d.html), drawn for the project in the style of
 * the other icons (24 x 24, strokes only): one path each. The new menus and the dashboard use them.
 */
const draw = (name: string, path: string) => createLucideIcon(`station-${name}`, [['path', { d: path, key: name }]]);

export const HomeIcon = draw('home', 'M3 11l9-8 9 8M5 9.5V21h5v-6h4v6h5V9.5');
export const PictureIcon = draw('image', 'M4 5h16v14H4zM4 16l5-5 4 4 3-2.5 4 3.5M15.5 9h.01');
export const GridIcon = draw('grid', 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z');
export const AnimationIcon = draw('film', 'M4 5h16v14H4zM10 9.5v5l4.5-2.5z');
export const RulesIcon = draw('wand', 'M5 19L15 9M17 3v4M15 5h4M19 11v3M17.5 12.5h3M8 4v3M6.5 5.5h3');
export const GuideIcon = draw('book', 'M5 4h12a2 2 0 0 1 2 2v14H7a2 2 0 0 1-2-2zM5 18a2 2 0 0 1 2-2h12M9 8h6');
export const AntennaIcon = draw('dish', 'M5 6a11 11 0 0 0 13 13zM12 12l4-4M9 17l-2 4h7M16 4a5 5 0 0 1 4 4');
export const ReceiverIcon = draw('chip', 'M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4');
export const SignalIcon = draw('wave', 'M2 12h3l2-6 3.5 13L14 4l2.5 11 1.5-3h4');
export const SatelliteIcon = draw('sat', 'M9 11l4-4 4 4-4 4zM4 8l4-4 3 3-4 4zM15 15l4-4 3 3-4 4zM5 15a5 5 0 0 0 4 4M4 19a1 1 0 0 0 1 1');
export const FlowIcon = draw('flow', 'M4 4h6v5H4zM14 15h6v5h-6zM10 6.5h4a3 3 0 0 1 3 3V15');
export const QualityIcon = draw('chart', 'M4 4v16h16M8 15l3.5-4 3 2.5L20 7');
export const PastIcon = draw('clock', 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3.5 2');
export const TextIcon = draw('text', 'M5 4h14v16H5zM8 8h8M8 12h8M8 16h5');
export const HealthIcon = draw('pulse', 'M3 12h4l2-5 4 10 2-5h6');
export const LogIcon = draw('list', 'M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01');
export const SettingsIcon = draw('gear', 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M18.7 5.3l-2.1 2.1M7.4 16.6l-2.1 2.1');
export const UsersIcon = draw('users', 'M9 5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7M2.5 20a6.5 6.5 0 0 1 13 0M16 5.5a3.5 3.5 0 0 1 0 6.5M18 14.5a6 6 0 0 1 3.5 5.5');
export const StorageIcon = draw('box', 'M4 4h16v5H4zM5.5 9v11h13V9M10 13h4');
export const SupportIcon = draw('plug', 'M8 3v5M16 3v5M5 8h14v3a7 7 0 0 1-14 0zM12 18v3');
export const PinIcon = draw('star', 'M12 3.5l2.7 5.5 6 .9-4.3 4.2 1 6L12 17.3 6.6 20.1l1-6L3.3 9.9l6-.9z');
export const SideMenuIcon = draw('side', 'M4 5h16v14H4zM9 5v14M15.5 10l-2 2 2 2');
export const BellIcon = draw('bell', 'M6 10a6 6 0 0 1 12 0c0 6 2.5 7 2.5 7h-17S6 16 6 10M10 20.5a2.2 2.2 0 0 0 4 0');
export const AlertIcon = draw('alert', 'M12 3.5L2.5 20h19zM12 10v4M12 17v.01');
export const EditIcon = draw('edit', 'M4 20l1-5L16 4l4 4L9 19z');
