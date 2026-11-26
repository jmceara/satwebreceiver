// SPDX-License-Identifier: GPL-3.0-or-later

import { SAVED, type SaveItem } from '../modules/configuration/itemSave';
import type { ScreenDescription } from '../shared/collection';

/**
 * A screen description with every kind of section and every standard state, for the tests of the
 * detail body and of the layout styles. Texts are in English; nothing here is shown by the application.
 */
export function collectionFixture(save: SaveItem = () => Promise.resolve(SAVED)): ScreenDescription {
  return {
    module: 'fixture-manager',
    title: 'Fixture manager',
    purpose: 'Items that exercise every part of a collection screen.',
    noun: { one: 'item', many: 'items' },
    empty: { title: 'No items', text: 'Nothing is listed as an example.' },
    summaryColumns: [{ id: 'band', label: 'Band' }],
    items: [
      {
        id: 'alpha',
        name: 'Alpha receiver',
        description: 'A receiver with every kind of section.',
        state: { name: 'Running' },
        tag: 'Active',
        summary: { band: 'L-band' },
        actions: [
          { id: 'stop', label: 'Stop', onAct: () => undefined, primary: true },
          { id: 'restart', label: 'Restart', onAct: () => undefined },
        ],
        alert: {
          tone: 'attention',
          title: 'Low signal',
          text: 'The last pass was weak.',
          link: { label: 'Open the beta item', to: '/fixture-manager/beta' },
        },
        sections: [
          {
            id: 'overview',
            label: 'Overview',
            blocks: [
              { kind: 'text', text: 'Alpha receives the L-band downlink.' },
              {
                kind: 'facts',
                flow: ['Receiver', 'Demodulation', 'Decoding', 'Products'],
                rows: [
                  { id: 'frequency', label: 'Frequency', value: '1694.1', unit: 'MHz', mono: true },
                  { id: 'symbolRate', label: 'Symbol rate', value: '927', unit: 'kSps', mono: true, note: 'Verified 2026-11-01 (operator guide)' },
                  { id: 'driver', label: 'Driver', value: 'airspy' },
                ],
              },
            ],
          },
          {
            id: 'settings',
            label: 'Settings',
            blocks: [
              {
                kind: 'settings',
                save,
                groups: [
                  {
                    id: 'reception',
                    label: 'Reception',
                    fields: [
                      { key: 'fixture.gain', option: 'gain', label: 'Gain', help: 'Gain of the tuner.', control: { type: 'number', unit: 'dB', min: 0, max: 40 }, value: 20, mode: 'simple' },
                      { key: 'fixture.biasTee', option: 'biasTee', label: 'Bias tee', help: 'Powers the LNA through the cable.', control: { type: 'switch' }, value: false, mode: 'simple' },
                      { key: 'fixture.sampleRate', option: 'sampleRate', label: 'Sample rate', control: { type: 'choice', choices: [{ value: '3000000', label: '3 MS/s' }] }, value: '3000000', mode: 'simple' },
                      { key: 'fixture.ppm', option: 'ppm', label: 'Frequency correction', help: 'Offset of the oscillator.', control: { type: 'number', unit: 'ppm' }, value: 0, mode: 'advanced' },
                    ],
                  },
                  {
                    id: 'tuning',
                    label: 'Tuning',
                    fields: [
                      { key: 'fixture.agc', option: 'agc', label: 'Automatic gain', control: { type: 'choice', choices: [{ value: 'off', label: 'Off' }, { value: 'on', label: 'On' }] }, value: 'off', mode: 'advanced' },
                      { key: 'fixture.label', option: 'label', label: 'Label', control: { type: 'text', maxLength: 40 }, value: 'roof', mode: 'advanced' },
                    ],
                  },
                ],
              },
            ],
          },
          {
            id: 'stages',
            label: 'Stages',
            blocks: [
              {
                kind: 'stages',
                stages: [
                  { id: 'demod', name: 'Demodulator', kind: 'bpsk', state: { name: 'Running' } },
                  { id: 'decode', name: 'Decoder', kind: 'viterbi', types: 'symbols → frames' },
                ],
              },
            ],
          },
          {
            id: 'capabilities',
            label: 'Capabilities',
            blocks: [
              {
                kind: 'chips',
                groups: [
                  { id: 'modes', label: 'Modes', chips: [{ label: 'HRIT' }, { label: 'LRIT', unsupported: true }] },
                  { id: 'formats', label: 'Formats', chips: [], empty: 'None declared' },
                ],
              },
            ],
          },
          {
            id: 'history',
            label: 'History',
            blocks: [
              {
                kind: 'events',
                events: [
                  { id: 'e1', time: '2026-11-20T10:00:00Z', state: { name: 'Stopped' }, text: 'Stopped by the operator' },
                  { id: 'e2', time: '2026-11-21T10:00:00Z', state: { name: 'Error', reason: 'USB lost' }, text: 'The device was unplugged' },
                ],
              },
            ],
          },
        ],
      },
      {
        id: 'beta',
        name: 'Beta receiver',
        description: 'A receiver that is not here.',
        state: { name: 'Unsupported' },
        sections: [{ id: 'overview', label: 'Overview', blocks: [{ kind: 'facts', rows: [{ id: 'driver', label: 'Driver', value: 'none' }] }] }],
      },
    ],
  };
}
