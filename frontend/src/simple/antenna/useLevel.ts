// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import { useAlignmentSignal } from '../../modules/antenna-alignment/useAlignmentSignal';
import { isActive } from '../../modules/pipeline-manager/parameters';
import { useStation } from '../useStation';
import { levelOf, NO_LEVEL, type SignalLevel } from './level';

/** The strength of the signal while the antenna is moved, as often as the station allows. Only the decoder is read. */
export function useLevel(): SignalLevel {
  const { services, reception } = useStation();
  const { api } = services;
  const source = useMemo(() => ({ api, socket: { subscribeSpectrum: () => () => undefined } }), [api]);
  const { signal, decoderSynchronized, failed } = useAlignmentSignal(source, null, 0);
  if (failed || reception === null || !isActive(reception.state.name)) return NO_LEVEL;
  return levelOf(signal, decoderSynchronized);
}
