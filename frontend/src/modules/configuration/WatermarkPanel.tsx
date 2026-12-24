// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useId, useRef, useState, type DragEvent } from 'react';

import { api as applicationApi } from '../../api';
import { isApiClientError } from '../../api/errors';
import {
  LOGO_TYPES,
  MAX_LOGO_BYTES,
  MAX_LOGO_SIDE,
  WATERMARK_SHAPES,
  watermarkApi,
  type MarkingStatus,
  type WatermarkApi,
  type WatermarkShape,
} from '../../api/watermark';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { WatermarkStage } from '../../components/WatermarkStage';
import {
  clampRect,
  placeAt,
  round,
  setField,
  snapLinesFor,
  type Rect,
} from '../../components/watermarkGeometry';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from './issueMessage';
import type { EntriesJson } from './sdrEntry';
import {
  DEFAULT_WATERMARK,
  MAX_TEXT_CHARS,
  MAX_TEXT_LINES,
  MIN_OPACITY,
  WATERMARK_ALIGNS,
  WATERMARK_ANCHORS,
  WATERMARK_FIELDS,
  WATERMARK_FONTS,
  WATERMARK_LOGO_POSITIONS,
  WATERMARK_MODES,
  WATERMARK_SCOPES,
  choiceAt,
  drawsLogo,
  drawsText,
  flagAt,
  fromPercent,
  insertField,
  isColour,
  lineCount,
  numberAt,
  partOf,
  setIn,
  textAt,
  toPercent,
  type WatermarkAnchor,
} from './watermarkModel';

/** One instance for the application: a new one at each render would restart the preview forever. */
const APPLICATION_WATERMARK = watermarkApi(applicationApi);

/** Pause of the editing before the station draws a new preview, in milliseconds. */
const PREVIEW_DELAY_MS = 350;
/** Longer side of the sample asked of the station, in pixels. */
const PREVIEW_WIDTH = 960;

const SHAPE_ASPECT: Record<WatermarkShape, number> = { '1:1': 1, '16:9': 16 / 9, '4:3': 4 / 3 };

/** `Partial` so a test double that has no logo or preview resources still renders the controls. */
export type WatermarkPanelApi = Partial<WatermarkApi>;

interface WatermarkPanelProps {
  readonly api?: WatermarkPanelApi | undefined;
  /** The draft of `images.watermark` the Images form holds; the page's Save stores it. */
  readonly value: EntriesJson;
  readonly onChange: (value: EntriesJson) => void;
  /** The problem of the field, from the server. */
  readonly error?: string | undefined;
}

const SCOPE_KEYS: Record<(typeof WATERMARK_SCOPES)[number], readonly [TranslationKey, TranslationKey]> = {
  off: ['watermarkAdmin.scope.off', 'watermarkAdmin.scope.offHelp'],
  publicGallery: ['watermarkAdmin.scope.publicGallery', 'watermarkAdmin.scope.publicGalleryHelp'],
  exports: ['watermarkAdmin.scope.exports', 'watermarkAdmin.scope.exportsHelp'],
  all: ['watermarkAdmin.scope.all', 'watermarkAdmin.scope.allHelp'],
};

const MODE_KEYS: Record<(typeof WATERMARK_MODES)[number], TranslationKey> = {
  text: 'watermarkAdmin.mode.text',
  textAndLogo: 'watermarkAdmin.mode.textAndLogo',
  logo: 'watermarkAdmin.mode.logo',
};

const FONT_KEYS: Record<(typeof WATERMARK_FONTS)[number], TranslationKey> = {
  sora: 'watermarkAdmin.font.sora',
  jetbrainsMono: 'watermarkAdmin.font.jetbrainsMono',
};

const FIELD_KEYS: Record<(typeof WATERMARK_FIELDS)[number], TranslationKey> = {
  station: 'watermarkAdmin.fieldName.station',
  satellite: 'watermarkAdmin.fieldName.satellite',
  product: 'watermarkAdmin.fieldName.product',
  channel: 'watermarkAdmin.fieldName.channel',
  region: 'watermarkAdmin.fieldName.region',
  time: 'watermarkAdmin.fieldName.time',
};

const ALIGN_KEYS: Record<(typeof WATERMARK_ALIGNS)[number], TranslationKey> = {
  left: 'watermarkAdmin.align.left',
  center: 'watermarkAdmin.align.center',
  right: 'watermarkAdmin.align.right',
};

const LOGO_POSITION_KEYS: Record<(typeof WATERMARK_LOGO_POSITIONS)[number], TranslationKey> = {
  left: 'watermarkAdmin.logoPosition.left',
  right: 'watermarkAdmin.logoPosition.right',
  above: 'watermarkAdmin.logoPosition.above',
  below: 'watermarkAdmin.logoPosition.below',
};

const ANCHOR_KEYS: Record<WatermarkAnchor, TranslationKey> = {
  topLeft: 'watermarkAdmin.anchor.topLeft',
  top: 'watermarkAdmin.anchor.top',
  topRight: 'watermarkAdmin.anchor.topRight',
  left: 'watermarkAdmin.anchor.left',
  center: 'watermarkAdmin.anchor.center',
  right: 'watermarkAdmin.anchor.right',
  bottomLeft: 'watermarkAdmin.anchor.bottomLeft',
  bottom: 'watermarkAdmin.anchor.bottom',
  bottomRight: 'watermarkAdmin.anchor.bottomRight',
};

const SHAPE_KEYS: Record<WatermarkShape, TranslationKey> = {
  '1:1': 'watermarkEditor.shape.disc',
  '16:9': 'watermarkEditor.shape.wide',
  '4:3': 'watermarkEditor.shape.standard',
};

interface PercentInputProps {
  readonly label: string;
  readonly help?: string | undefined;
  /** The value as a fraction. */
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly onCommit: (value: number) => void;
  readonly disabled?: boolean | undefined;
}

/** A fraction edited as a percentage: a half-typed number is kept as typed and only a valid one reaches the draft. */
function PercentInput({ label, help, value, min, max, onCommit, disabled }: PercentInputProps) {
  const { t } = useI18n();
  const [edit, setEdit] = useState({ text: toPercent(value), seen: value });
  // A value changed from elsewhere (the stage, the nine places) replaces what was typed; one that is what was typed
  // keeps it, so a half-typed number is not rewritten under the cursor.
  let text = edit.text;
  if (edit.seen !== value) {
    if (fromPercent(edit.text) !== value) text = toPercent(value);
    setEdit({ text, seen: value });
  }
  const setText = (next: string) => {
    setEdit({ text: next, seen: value });
  };
  const parsed = fromPercent(text);
  const valid = parsed !== null && parsed >= min - 1e-9 && parsed <= max + 1e-9;
  return (
    <Field
      label={label}
      help={help}
      error={valid ? undefined : t('watermarkAdmin.percentRange', { min: toPercent(min), max: toPercent(max) })}
    >
      {(control) => (
        <Input
          {...control}
          inputMode="decimal"
          value={text}
          disabled={disabled}
          onChange={(event) => {
            setText(event.target.value);
            const next = fromPercent(event.target.value);
            if (next !== null && next >= min - 1e-9 && next <= max + 1e-9) onCommit(next);
          }}
        />
      )}
    </Field>
  );
}

interface RangeInputProps {
  readonly label: string;
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly onCommit: (value: number) => void;
}

/** A fraction between `min` and `max` on a slider, shown as a percentage. */
function RangeInput({ label, value, min, max, onCommit }: RangeInputProps) {
  return (
    <Field label={label}>
      {(control) => (
        <div className="watermark-range">
          <input
            {...control}
            type="range"
            min={Math.round(min * 100)}
            max={Math.round(max * 100)}
            step={5}
            value={Math.round(value * 100)}
            onChange={(event) => {
              onCommit(Number(event.target.value) / 100);
            }}
          />
          <output htmlFor={control.id}>{toPercent(value)}%</output>
        </div>
      )}
    </Field>
  );
}

interface ColourInputProps {
  readonly label: string;
  readonly value: string;
  readonly onCommit: (value: string) => void;
}

/** A colour: the picker and the `#rrggbb` text, which the station validates again. */
function ColourInput({ label, value, onCommit }: ColourInputProps) {
  const { t } = useI18n();
  const [edit, setEdit] = useState({ text: value, seen: value });
  let text = edit.text;
  if (edit.seen !== value) {
    if (edit.text.toLowerCase() !== value.toLowerCase()) text = value;
    setEdit({ text, seen: value });
  }
  const setText = (next: string) => {
    setEdit({ text: next, seen: value });
  };
  return (
    <Field label={label} error={isColour(text) ? undefined : t('watermarkAdmin.colourInvalid')}>
      {(control) => (
        <div className="watermark-colour">
          <input
            type="color"
            aria-label={label}
            value={isColour(value) ? value.toLowerCase() : '#000000'}
            onChange={(event) => {
              onCommit(event.target.value);
            }}
          />
          <Input
            {...control}
            value={text}
            maxLength={7}
            spellCheck={false}
            onChange={(event) => {
              setText(event.target.value);
              if (isColour(event.target.value)) onCommit(event.target.value.toLowerCase());
            }}
          />
        </div>
      )}
    </Field>
  );
}

/**
 * The watermark of task 396 (ADR-043), in Configuration → Images: where it applies, what it says and looks like, the
 * logo, and its place and size, edited by dragging a rectangle over a sample the station marks with the engine that marks
 * the real files, so what is seen is what is stored. It edits `images.watermark` inside the form, which saves it with the
 * rest of the page.
 */
export function WatermarkPanel({ api = APPLICATION_WATERMARK, value, onChange, error }: WatermarkPanelProps) {
  const { t } = useI18n();
  const headingId = useId();
  const textRef = useRef<HTMLTextAreaElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const [shape, setShape] = useState<WatermarkShape>('1:1');
  const [lockShape, setLockShape] = useState(true);
  const [preview, setPreview] = useState<{ readonly src: string; readonly shape: WatermarkShape } | null>(null);
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [logoProblem, setLogoProblem] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  const [dropping, setDropping] = useState(false);
  const [logoMissing, setLogoMissing] = useState(false);

  const text = partOf(value, 'text');
  const outline = partOf(value, 'text', 'outline');
  const shadow = partOf(value, 'shadow');
  const logo = partOf(value, 'logo');
  const placement = partOf(value, 'placement');
  const repeat = partOf(value, 'repeat');
  const D = DEFAULT_WATERMARK;

  const scope = choiceAt(value, 'scope', WATERMARK_SCOPES, D.scope);
  const mode = choiceAt(value, 'mode', WATERMARK_MODES, D.mode);
  const content = textAt(text, 'content', D.text.content);
  const logoFile = textAt(logo, 'file', D.logo.file);
  const margin = numberAt(placement, 'margin', D.placement.margin);
  const rect: Rect = {
    x: numberAt(placement, 'x', D.placement.x),
    y: numberAt(placement, 'y', D.placement.y),
    width: numberAt(placement, 'width', D.placement.width),
    height: numberAt(placement, 'height', D.placement.height),
  };
  const size = numberAt(text, 'size', D.text.size);
  const anchor = choiceAt(placement, 'anchor', WATERMARK_ANCHORS, D.placement.anchor);
  const aspect = SHAPE_ASPECT[shape];
  const lines = snapLinesFor(margin, aspect);

  const set = (path: readonly string[], next: unknown) => {
    onChange(setIn(value, path, next));
  };
  const setRect = (next: Rect) => {
    const clean = clampRect({ x: round(next.x), y: round(next.y), width: round(next.width), height: round(next.height) });
    onChange(
      setIn(value, ['placement'], {
        ...partOf(value, 'placement'),
        x: clean.x,
        y: clean.y,
        width: clean.width,
        height: clean.height,
      }),
    );
  };

  // The preview: the station draws the sample with the draft, a moment after the editing paused. `settled` is the
  // request the last answer belongs to, so a request in flight is simply a key that is not settled yet.
  const standIn = t('watermarkEditor.standIn');
  const draftKey = JSON.stringify(value);
  const requestKey = `${shape}|${draftKey}`;
  const [settled, setSettled] = useState('');
  const busy = api.previewWatermark !== undefined && settled !== requestKey;
  const previewResource = api.previewWatermark;
  useEffect(() => {
    if (previewResource === undefined) return undefined;
    const controller = new AbortController();
    const key = `${shape}|${draftKey}`;
    const timer = setTimeout(() => {
      // A text that is not written yet is drawn as a stand-in, so the place can be chosen before the words are.
      let draft = JSON.parse(draftKey) as Record<string, unknown>;
      if (drawsText(choiceAt(draft, 'mode', WATERMARK_MODES, 'text')) && textAt(partOf(draft, 'text'), 'content', '').trim() === '') {
        draft = setIn(draft, ['text', 'content'], standIn);
      }
      previewResource(draft, shape, PREVIEW_WIDTH, { signal: controller.signal })
        .then((drawn) => {
          setPreview({ src: `data:${drawn.mediaType};base64,${drawn.image}`, shape });
          setProblems([]);
        })
        .catch((failure: unknown) => {
          if (controller.signal.aborted) return;
          setProblems(
            isApiClientError(failure)
              ? failure.fields.length > 0
                ? failure.fields.map((field) => `${field.field.replace('images.watermark.', '')}: ${issueMessage({ code: field.code }, t, field.message)}`)
                : [failure.message]
              : [t('watermarkEditor.previewFailed')],
          );
        })
        .finally(() => {
          if (!controller.signal.aborted) setSettled(key);
        });
    }, PREVIEW_DELAY_MS);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [draftKey, shape, previewResource, t, standIn]);

  // The draft as it is now, for the upload that answers later: what was typed meanwhile is not lost.
  const latest = useRef(value);
  useEffect(() => {
    latest.current = value;
  });

  const upload = useCallback(
    async (file: File) => {
      setLogoProblem(null);
      if (api.uploadWatermarkLogo === undefined) return;
      if (file.size > MAX_LOGO_BYTES) {
        setLogoProblem(t('watermarkAdmin.logoTooLarge'));
        return;
      }
      if (!(LOGO_TYPES as readonly string[]).includes(file.type)) {
        setLogoProblem(t('watermarkAdmin.logoType'));
        return;
      }
      setUploading(true);
      try {
        const stored = await api.uploadWatermarkLogo(file);
        setLogoMissing(false);
        onChange(setIn(latest.current, ['logo', 'file'], stored.file));
      } catch (failure) {
        setLogoProblem(isApiClientError(failure) ? failure.fields[0]?.message ?? failure.message : t('watermarkAdmin.logoFailed'));
      } finally {
        setUploading(false);
      }
    },
    [api, onChange, t],
  );

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    setDropping(false);
    const file = event.dataTransfer.files[0];
    if (file !== undefined) void upload(file);
  };

  const addField = (name: string) => {
    const area = textRef.current;
    const done = insertField(content, name, area?.selectionStart ?? content.length, area?.selectionEnd ?? content.length);
    set(['text', 'content'], done.text);
    requestAnimationFrame(() => {
      area?.focus();
      area?.setSelectionRange(done.caret, done.caret);
    });
  };

  const showText = drawsText(mode);
  const showLogo = drawsLogo(mode);
  const lineProblem = lineCount(content) > MAX_TEXT_LINES;
  const logoUrl = logoFile !== '' ? api.logoUrl?.(logoFile) : undefined;
  const nine = ([0, 1, 2] as const).flatMap((row) => ([0, 1, 2] as const).map((column) => ({ row, column })));
  const anchorOf = (column: number, row: number): WatermarkAnchor => WATERMARK_ANCHORS[row * 3 + column] ?? 'center';

  return (
    <section className="watermark-panel" aria-labelledby={headingId}>
      <h3 id={headingId}>{t('watermarkAdmin.title')}</h3>
      <p className="field-help">{t('watermarkAdmin.intro')}</p>
      {error !== undefined && <Alert tone="error">{error}</Alert>}

      <fieldset>
        <legend>{t('watermarkAdmin.scope.legend')}</legend>
        <div className="watermark-scopes" role="radiogroup" aria-label={t('watermarkAdmin.scope.legend')}>
          {WATERMARK_SCOPES.map((option) => (
            <label key={option} className="watermark-choice">
              <input
                type="radio"
                name="watermark-scope"
                checked={scope === option}
                onChange={() => {
                  set(['scope'], option);
                }}
              />
              <span className="watermark-choice-text">
                <span>{t(SCOPE_KEYS[option][0])}</span>
                <span className="watermark-choice-help">{t(SCOPE_KEYS[option][1])}</span>
              </span>
            </label>
          ))}
        </div>
        <p className="field-help">{t('watermarkAdmin.scope.original')}</p>
        {scope !== 'off' && scope !== 'exports' && <Alert tone="info">{t('watermarkAdmin.scope.galleryRule')}</Alert>}
      </fieldset>

      <fieldset>
        <legend>{t('watermarkAdmin.mode.legend')}</legend>
        <div className="watermark-modes" role="radiogroup" aria-label={t('watermarkAdmin.mode.legend')}>
          {WATERMARK_MODES.map((option) => (
            <label key={option} className="watermark-choice">
              <input
                type="radio"
                name="watermark-mode"
                checked={mode === option}
                onChange={() => {
                  set(['mode'], option);
                }}
              />
              <span>{t(MODE_KEYS[option])}</span>
            </label>
          ))}
        </div>
      </fieldset>

      {showText && (
        <fieldset>
          <legend>{t('watermarkAdmin.text.legend')}</legend>
          <Field
            label={t('watermarkAdmin.text.content')}
            help={t('watermarkAdmin.text.contentHelp', { chars: MAX_TEXT_CHARS, lines: MAX_TEXT_LINES })}
            error={lineProblem ? t('watermarkAdmin.text.tooManyLines', { lines: MAX_TEXT_LINES }) : undefined}
          >
            {(control) => (
              <Textarea
                {...control}
                ref={textRef}
                rows={3}
                maxLength={MAX_TEXT_CHARS}
                value={content}
                onChange={(event) => {
                  set(['text', 'content'], event.target.value);
                }}
              />
            )}
          </Field>
          <div className="watermark-fields" role="group" aria-label={t('watermarkAdmin.text.insert')}>
            {WATERMARK_FIELDS.map((name) => (
              <Button
                key={name}
                variant="outline"
                size="small"
                onClick={() => {
                  addField(name);
                }}
              >
                {t(FIELD_KEYS[name])}
              </Button>
            ))}
          </div>
          {content.includes('{station}') && <p className="field-help">{t('watermarkAdmin.text.stationPublic')}</p>}
          <FormGrid>
            <Field label={t('watermarkAdmin.text.font')}>
              {(control) => (
                <Select
                  {...control}
                  value={choiceAt(text, 'font', WATERMARK_FONTS, D.text.font)}
                  onChange={(event) => {
                    set(['text', 'font'], event.target.value);
                  }}
                >
                  {WATERMARK_FONTS.map((font) => (
                    <option key={font} value={font}>
                      {t(FONT_KEYS[font])}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('watermarkAdmin.text.align')}>
              {(control) => (
                <Select
                  {...control}
                  value={choiceAt(text, 'align', WATERMARK_ALIGNS, D.text.align)}
                  onChange={(event) => {
                    set(['text', 'align'], event.target.value);
                  }}
                >
                  {WATERMARK_ALIGNS.map((align) => (
                    <option key={align} value={align}>
                      {t(ALIGN_KEYS[align])}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <div className="field">
              <Switch
                label={t('watermarkAdmin.text.bold')}
                checked={flagAt(text, 'bold', D.text.bold)}
                onChange={(event) => {
                  set(['text', 'bold'], event.target.checked);
                }}
              />
            </div>
            <div className="field">
              <Switch
                label={t('watermarkAdmin.text.wrap')}
                checked={flagAt(text, 'wrap', D.text.wrap)}
                onChange={(event) => {
                  set(['text', 'wrap'], event.target.checked);
                }}
              />
            </div>
            <div className="field">
              <Switch
                label={t('watermarkAdmin.text.fit')}
                help={t('watermarkAdmin.text.fitHelp')}
                checked={size === 0}
                onChange={(event) => {
                  set(['text', 'size'], event.target.checked ? 0 : 0.04);
                }}
              />
            </div>
            {size !== 0 && (
              <PercentInput
                label={t('watermarkAdmin.text.size')}
                help={t('watermarkAdmin.text.sizeHelp')}
                value={size}
                min={0.005}
                max={1}
                onCommit={(next) => {
                  set(['text', 'size'], next);
                }}
              />
            )}
            <ColourInput
              label={t('watermarkAdmin.text.colour')}
              value={textAt(text, 'colour', D.text.colour)}
              onCommit={(next) => {
                set(['text', 'colour'], next);
              }}
            />
            <RangeInput
              label={t('watermarkAdmin.opacity')}
              value={numberAt(text, 'opacity', D.text.opacity)}
              min={MIN_OPACITY}
              max={1}
              onCommit={(next) => {
                set(['text', 'opacity'], next);
              }}
            />
          </FormGrid>
          <fieldset>
            <legend>{t('watermarkAdmin.outline.legend')}</legend>
            <Switch
              label={t('watermarkAdmin.outline.enabled')}
              checked={flagAt(outline, 'enabled', D.text.outline.enabled)}
              onChange={(event) => {
                set(['text', 'outline', 'enabled'], event.target.checked);
              }}
            />
            {flagAt(outline, 'enabled', D.text.outline.enabled) && (
              <FormGrid>
                <PercentInput
                  label={t('watermarkAdmin.outline.width')}
                  help={t('watermarkAdmin.ofTextSize')}
                  value={numberAt(outline, 'width', D.text.outline.width)}
                  min={0}
                  max={0.3}
                  onCommit={(next) => {
                    set(['text', 'outline', 'width'], next);
                  }}
                />
                <ColourInput
                  label={t('watermarkAdmin.outline.colour')}
                  value={textAt(outline, 'colour', D.text.outline.colour)}
                  onCommit={(next) => {
                    set(['text', 'outline', 'colour'], next);
                  }}
                />
              </FormGrid>
            )}
          </fieldset>
        </fieldset>
      )}

      <fieldset>
        <legend>{t('watermarkAdmin.shadow.legend')}</legend>
        <Switch
          label={t('watermarkAdmin.shadow.enabled')}
          checked={flagAt(shadow, 'enabled', D.shadow.enabled)}
          onChange={(event) => {
            set(['shadow', 'enabled'], event.target.checked);
          }}
        />
        {flagAt(shadow, 'enabled', D.shadow.enabled) && (
          <FormGrid>
            <PercentInput
              label={t('watermarkAdmin.shadow.offsetX')}
              help={t('watermarkAdmin.ofTextSize')}
              value={numberAt(shadow, 'offsetX', D.shadow.offsetX)}
              min={-1}
              max={1}
              onCommit={(next) => {
                set(['shadow', 'offsetX'], next);
              }}
            />
            <PercentInput
              label={t('watermarkAdmin.shadow.offsetY')}
              help={t('watermarkAdmin.ofTextSize')}
              value={numberAt(shadow, 'offsetY', D.shadow.offsetY)}
              min={-1}
              max={1}
              onCommit={(next) => {
                set(['shadow', 'offsetY'], next);
              }}
            />
            <PercentInput
              label={t('watermarkAdmin.shadow.blur')}
              help={t('watermarkAdmin.ofTextSize')}
              value={numberAt(shadow, 'blur', D.shadow.blur)}
              min={0}
              max={1}
              onCommit={(next) => {
                set(['shadow', 'blur'], next);
              }}
            />
            <ColourInput
              label={t('watermarkAdmin.shadow.colour')}
              value={textAt(shadow, 'colour', D.shadow.colour)}
              onCommit={(next) => {
                set(['shadow', 'colour'], next);
              }}
            />
            <RangeInput
              label={t('watermarkAdmin.opacity')}
              value={numberAt(shadow, 'opacity', D.shadow.opacity)}
              min={0}
              max={1}
              onCommit={(next) => {
                set(['shadow', 'opacity'], next);
              }}
            />
          </FormGrid>
        )}
      </fieldset>

      {showLogo && (
        <fieldset className="watermark-logo">
          <legend>{t('watermarkAdmin.logo.legend')}</legend>
          <div
            className="watermark-logo-drop"
            data-over={dropping ? 'true' : undefined}
            onDragOver={(event) => {
              event.preventDefault();
              setDropping(true);
            }}
            onDragLeave={() => {
              setDropping(false);
            }}
            onDrop={onDrop}
          >
            {logoUrl !== undefined && !logoMissing && (
              <img
                className="watermark-logo-thumb"
                src={logoUrl}
                alt={t('watermarkAdmin.logo.current')}
                onError={() => {
                  setLogoMissing(true);
                }}
                onLoad={() => {
                  setLogoMissing(false);
                }}
              />
            )}
            <input
              ref={fileRef}
              type="file"
              className="visually-hidden"
              accept={LOGO_TYPES.join(',')}
              aria-label={t('watermarkAdmin.logo.choose')}
              tabIndex={-1}
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (file !== undefined) void upload(file);
                event.target.value = '';
              }}
            />
            <Button
              variant="secondary"
              disabled={uploading}
              onClick={() => {
                fileRef.current?.click();
              }}
            >
              {logoFile === '' ? t('watermarkAdmin.logo.choose') : t('watermarkAdmin.logo.replace')}
            </Button>
            {logoFile !== '' && (
              <Button
                variant="ghost"
                disabled={uploading}
                onClick={() => {
                  set(['logo', 'file'], '');
                  setLogoMissing(false);
                }}
              >
                {t('watermarkAdmin.logo.remove')}
              </Button>
            )}
            <span className="watermark-status" role="status">
              {uploading ? t('watermarkAdmin.logo.uploading') : logoFile === '' ? t('watermarkAdmin.logo.drop') : ''}
            </span>
          </div>
          <p className="field-help">{t('watermarkAdmin.logo.limits', { size: MAX_LOGO_BYTES / (1024 * 1024), side: MAX_LOGO_SIDE })}</p>
          {logoProblem !== null && <Alert tone="error">{logoProblem}</Alert>}
          {logoMissing && <Alert tone="attention">{t('watermarkAdmin.logo.missing')}</Alert>}
          {logoFile === '' && <Alert tone="attention">{t('watermarkAdmin.logo.needed')}</Alert>}
          {mode === 'textAndLogo' && (
            <FormGrid>
              <Field label={t('watermarkAdmin.logo.position')}>
                {(control) => (
                  <Select
                    {...control}
                    value={choiceAt(logo, 'position', WATERMARK_LOGO_POSITIONS, D.logo.position)}
                    onChange={(event) => {
                      set(['logo', 'position'], event.target.value);
                    }}
                  >
                    {WATERMARK_LOGO_POSITIONS.map((position) => (
                      <option key={position} value={position}>
                        {t(LOGO_POSITION_KEYS[position])}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <PercentInput
                label={t('watermarkAdmin.logo.scale')}
                help={t('watermarkAdmin.logo.scaleHelp')}
                value={numberAt(logo, 'scale', D.logo.scale)}
                min={0.25}
                max={10}
                onCommit={(next) => {
                  set(['logo', 'scale'], next);
                }}
              />
              <PercentInput
                label={t('watermarkAdmin.logo.spacing')}
                help={t('watermarkAdmin.ofTextSize')}
                value={numberAt(logo, 'spacing', D.logo.spacing)}
                min={0}
                max={4}
                onCommit={(next) => {
                  set(['logo', 'spacing'], next);
                }}
              />
            </FormGrid>
          )}
          <RangeInput
            label={t('watermarkAdmin.logo.opacity')}
            value={numberAt(logo, 'opacity', D.logo.opacity)}
            min={MIN_OPACITY}
            max={1}
            onCommit={(next) => {
              set(['logo', 'opacity'], next);
            }}
          />
        </fieldset>
      )}

      <fieldset className="watermark-editor">
        <legend>{t('watermarkEditor.legend')}</legend>
        <p className="field-help">{t('watermarkEditor.intro')}</p>
        <div className="watermark-editor-bar">
          <div className="watermark-shapes" role="group" aria-label={t('watermarkEditor.shapes')}>
            {WATERMARK_SHAPES.map((option) => (
              <Button
                key={option}
                variant={shape === option ? 'primary' : 'outline'}
                size="small"
                aria-pressed={shape === option}
                onClick={() => {
                  setShape(option);
                }}
              >
                {t(SHAPE_KEYS[option])}
              </Button>
            ))}
          </div>
          <Switch
            label={t('watermarkEditor.lock')}
            help={t('watermarkEditor.lockHelp')}
            checked={lockShape}
            onChange={(event) => {
              setLockShape(event.target.checked);
            }}
          />
        </div>
        {problems.length > 0 && (
          <Alert tone="attention" title={t('watermarkEditor.cannotDraw')}>
            <ul>
              {problems.map((problem) => (
                <li key={problem}>{problem}</li>
              ))}
            </ul>
          </Alert>
        )}
        <WatermarkStage
          rect={rect}
          onChange={setRect}
          aspect={aspect}
          imageSrc={preview !== null && preview.shape === shape ? preview.src : null}
          margin={margin}
          lockShape={lockShape}
          busy={busy}
        />
        <p className="watermark-sample-note">{t('watermarkEditor.sampleNote')}</p>
        <div className="watermark-editor-bar">
          <div className="watermark-nine" role="group" aria-label={t('watermarkEditor.nine')}>
            {nine.map(({ row, column }) => {
              const place = anchorOf(column, row);
              return (
                <button
                  key={place}
                  type="button"
                  aria-label={t(ANCHOR_KEYS[place])}
                  title={t(ANCHOR_KEYS[place])}
                  aria-pressed={anchor === place}
                  onClick={() => {
                    const moved = placeAt(rect, column, row, lines);
                    onChange(
                      setIn(value, ['placement'], {
                        ...partOf(value, 'placement'),
                        anchor: place,
                        x: round(moved.x),
                        y: round(moved.y),
                      }),
                    );
                  }}
                />
              );
            })}
          </div>
          <Button
            variant="ghost"
            size="small"
            onClick={() => {
              onChange(setIn(value, ['placement'], { ...D.placement }));
            }}
          >
            {t('watermarkEditor.reset')}
          </Button>
        </div>
        <div className="watermark-numbers">
          {(
            [
              ['x', 'watermarkEditor.x'],
              ['y', 'watermarkEditor.y'],
              ['width', 'watermarkEditor.width'],
              ['height', 'watermarkEditor.height'],
            ] as const
          ).map(([name, key]) => (
            <PercentInput
              key={name}
              label={t(key)}
              value={rect[name]}
              min={name === 'width' || name === 'height' ? 0.02 : 0}
              max={1}
              onCommit={(next) => {
                setRect(setField(rect, name, next));
              }}
            />
          ))}
        </div>
        <FormGrid>
          <Field label={t('watermarkEditor.anchor')} help={t('watermarkEditor.anchorHelp')}>
            {(control) => (
              <Select
                {...control}
                value={anchor}
                onChange={(event) => {
                  set(['placement', 'anchor'], event.target.value);
                }}
              >
                {WATERMARK_ANCHORS.map((place) => (
                  <option key={place} value={place}>
                    {t(ANCHOR_KEYS[place])}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          <PercentInput
            label={t('watermarkEditor.margin')}
            help={t('watermarkEditor.marginHelp')}
            value={margin}
            min={0}
            max={0.25}
            onCommit={(next) => {
              set(['placement', 'margin'], next);
            }}
          />
          <div className="field">
            <Switch
              label={t('watermarkEditor.repeat')}
              help={t('watermarkEditor.repeatHelp')}
              checked={flagAt(repeat, 'enabled', D.repeat.enabled)}
              onChange={(event) => {
                set(['repeat', 'enabled'], event.target.checked);
              }}
            />
          </div>
          {flagAt(repeat, 'enabled', D.repeat.enabled) && (
            <PercentInput
              label={t('watermarkEditor.gap')}
              help={t('watermarkEditor.gapHelp')}
              value={numberAt(repeat, 'gap', D.repeat.gap)}
              min={0}
              max={1}
              onCommit={(next) => {
                set(['repeat', 'gap'], next);
              }}
            />
          )}
        </FormGrid>
      </fieldset>

      <MarkingProgress api={api} scope={scope} />
    </section>
  );
}

/** How often the progress of the marked files is read while the panel is open, in milliseconds. */
const MARKING_POLL_MS = 3000;

const SCOPES_WITH_GALLERY: readonly string[] = ['publicGallery', 'all'];

interface MarkingProgressProps {
  readonly api: WatermarkPanelApi;
  /** The scope the form holds now, saved or not. */
  readonly scope: string;
}

/**
 * The marked files of the public gallery (task 397): how many products have the copy of the saved mark, how many are out
 * of date, what the thread is doing, with the buttons to make them now or stop. The numbers are those of the saved
 * configuration: a change in the form applies when the page is saved, so the panel warns first.
 */
function MarkingProgress({ api, scope }: MarkingProgressProps) {
  const { t, formatNumber } = useI18n();
  const [status, setStatus] = useState<MarkingStatus | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);

  const { markingStatus, regenerateMarks, cancelMarking } = api;

  useEffect(() => {
    if (markingStatus === undefined) {
      return undefined;
    }
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const controller = new AbortController();
    const look = () => {
      markingStatus({ signal: controller.signal })
        .then((next) => {
          if (alive) {
            setStatus(next);
            setProblem(null);
          }
        })
        .catch((cause: unknown) => {
          if (alive && !controller.signal.aborted) {
            setProblem(isApiClientError(cause) ? cause.message : t('watermarkAdmin.marking.unreadable'));
          }
        })
        .finally(() => {
          if (alive) {
            timer = setTimeout(look, MARKING_POLL_MS);
          }
        });
    };
    look();
    return () => {
      alive = false;
      controller.abort();
      if (timer !== undefined) {
        clearTimeout(timer);
      }
    };
  }, [markingStatus, t]);

  const ask = useCallback(
    (action: 'regenerate' | 'cancel') => {
      if (markingStatus === undefined || regenerateMarks === undefined || cancelMarking === undefined) {
        return;
      }
      setAsking(true);
      const done = action === 'regenerate' ? regenerateMarks() : cancelMarking();
      done
        .then(() => markingStatus())
        .then(setStatus)
        .catch((cause: unknown) => {
          setProblem(isApiClientError(cause) ? cause.message : t('watermarkAdmin.marking.unreadable'));
        })
        .finally(() => {
          setAsking(false);
        });
    },
    [markingStatus, regenerateMarks, cancelMarking, t],
  );

  if (markingStatus === undefined) {
    return null;
  }
  const coversNow = SCOPES_WITH_GALLERY.includes(scope);
  const coveredBefore = status !== null && SCOPES_WITH_GALLERY.includes(status.scope);
  const running = status !== null && (status.state === 'scanning' || status.state === 'working');

  return (
    <fieldset className="watermark-marking" aria-live="polite">
      <legend>{t('watermarkAdmin.marking.legend')}</legend>
      {coversNow && !coveredBefore && <Alert tone="attention">{t('watermarkAdmin.marking.transition')}</Alert>}
      {problem !== null && <Alert tone="error">{problem}</Alert>}
      {status === null && problem === null && <p className="field-help">{t('watermarkAdmin.marking.loading')}</p>}
      {status !== null && (
        <>
          <p>
            <strong>{t(`watermarkAdmin.marking.state.${status.state}`)}</strong>
            {status.reason !== null && <> — {status.reason}</>}
          </p>
          {status.state !== 'off' && status.state !== 'unavailable' && (
            <ul className="watermark-marking-counts">
              <li>{t('watermarkAdmin.marking.ready', { count: formatNumber(status.ready) })}</li>
              <li>{t('watermarkAdmin.marking.outOfDate', { count: formatNumber(status.outOfDate) })}</li>
              {status.unmarkable > 0 && (
                <li>{t('watermarkAdmin.marking.unmarkable', { count: formatNumber(status.unmarkable) })}</li>
              )}
              {status.dropped > 0 && (
                <li>{t('watermarkAdmin.marking.dropped', { count: formatNumber(status.dropped) })}</li>
              )}
              <li>{t('watermarkAdmin.marking.size', { megabytes: formatNumber(Math.round(status.markedBytes / 1048576)) })}</li>
            </ul>
          )}
          {status.lastError !== null && (
            <p className="field-help">{t('watermarkAdmin.marking.lastError', { reason: status.lastError })}</p>
          )}
          <p className="field-help">
            {status.state === 'off' && !status.galleryEnabled && coveredBefore
              ? t('watermarkAdmin.marking.galleryOff')
              : t('watermarkAdmin.marking.help', { rate: formatNumber(status.perMinute) })}
          </p>
          <div className="watermark-marking-actions">
            <Button
              variant="secondary"
              size="small"
              disabled={asking || status.state === 'off' || status.state === 'unavailable'}
              onClick={() => {
                ask('regenerate');
              }}
            >
              {t('watermarkAdmin.marking.regenerate')}
            </Button>
            <Button
              variant="ghost"
              size="small"
              disabled={asking || !running}
              onClick={() => {
                ask('cancel');
              }}
            >
              {t('watermarkAdmin.marking.cancel')}
            </Button>
          </div>
        </>
      )}
    </fieldset>
  );
}
